//! A fake qBittorrent engine for tests: a loopback HTTP server that answers
//! like qBittorrent 5.2.4 did when the fixtures were recorded
//! (`capture_fixtures.sh`).

use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;

use tiny_http::{Header, Response, Server};

pub const USERNAME: &str = "admin";
pub const PASSWORD: &str = "secret";

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures/qbt-5.2");

/// The recorded body of a fixture, by name without extension.
#[must_use]
pub fn fixture(name: &str) -> String {
    for ext in ["json", "txt"] {
        if let Ok(body) = std::fs::read_to_string(format!("{FIXTURES}/{name}.{ext}")) {
            return body;
        }
    }
    String::new()
}

/// The raw bytes of a fixture file, by full name (`sample.torrent`).
#[must_use]
pub fn fixture_bytes(file: &str) -> Vec<u8> {
    std::fs::read(format!("{FIXTURES}/{file}")).unwrap_or_default()
}

/// One part of a `multipart/form-data` body.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Part {
    pub name: String,
    pub filename: Option<String>,
    pub bytes: Vec<u8>,
}

/// One request the fake received.
#[derive(Debug, Clone)]
pub struct Request {
    pub method: String,
    pub path: String,
    pub query: String,
    pub body: Vec<u8>,
    pub headers: Vec<(String, String)>,
    /// Whether it carried a cookie the fake had issued and not expired.
    pub authorized: bool,
}

impl Request {
    #[must_use]
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }

    /// The value of `key` in the query string, the url-encoded form body or
    /// a text part of a multipart body.
    #[must_use]
    pub fn param(&self, key: &str) -> Option<String> {
        if let Some(part) = self.part(key) {
            return Some(String::from_utf8_lossy(&part.bytes).into_owned());
        }
        let form = if self.boundary().is_some() {
            String::new()
        } else {
            String::from_utf8_lossy(&self.body).into_owned()
        };
        self.query
            .split('&')
            .chain(form.split('&'))
            .filter_map(|pair| pair.split_once('='))
            .find(|(name, _)| *name == key)
            .map(|(_, value)| decode(value))
    }

    fn boundary(&self) -> Option<String> {
        let content_type = self.header("Content-Type")?;
        if !content_type.starts_with("multipart/form-data") {
            return None;
        }
        content_type
            .split(';')
            .filter_map(|p| p.trim().strip_prefix("boundary="))
            .map(|b| b.trim_matches('"').to_owned())
            .next()
    }

    /// The parts of a multipart body, in order.
    #[must_use]
    pub fn parts(&self) -> Vec<Part> {
        let Some(boundary) = self.boundary() else {
            return Vec::new();
        };
        let delimiter = format!("--{boundary}");
        let mut parts = Vec::new();
        for chunk in split_bytes(&self.body, delimiter.as_bytes())
            .into_iter()
            .skip(1)
        {
            if chunk.starts_with(b"--") {
                break;
            }
            let chunk = chunk.strip_prefix(b"\r\n").unwrap_or(chunk);
            let Some(end) = find(chunk, b"\r\n\r\n") else {
                continue;
            };
            let head = String::from_utf8_lossy(&chunk[..end]);
            let body = &chunk[end + 4..];
            let bytes = body.strip_suffix(b"\r\n").unwrap_or(body);
            let field = |key: &str| {
                let prefix = format!("{key}=\"");
                head.split(';')
                    .find_map(|p| p.trim().strip_prefix(&prefix))
                    .and_then(|v| v.split('"').next())
                    .map(ToOwned::to_owned)
            };
            parts.push(Part {
                name: field("name").unwrap_or_default(),
                filename: field("filename"),
                bytes: bytes.to_vec(),
            });
        }
        parts
    }

    #[must_use]
    pub fn part(&self, name: &str) -> Option<Part> {
        self.parts().into_iter().find(|part| part.name == name)
    }
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|w| w == needle)
}

fn split_bytes<'a>(haystack: &'a [u8], needle: &[u8]) -> Vec<&'a [u8]> {
    let mut out = Vec::new();
    let mut rest = haystack;
    while let Some(at) = find(rest, needle) {
        out.push(&rest[..at]);
        rest = &rest[at + needle.len()..];
    }
    out.push(rest);
    out
}

fn decode(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => out.push(b' '),
            b'%' if i + 2 < bytes.len() => {
                let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).unwrap_or("");
                if let Ok(byte) = u8::from_str_radix(hex, 16) {
                    out.push(byte);
                    i += 2;
                } else {
                    out.push(b'%');
                }
            }
            byte => out.push(byte),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// A canned answer.
#[derive(Debug, Clone)]
pub struct Answer {
    pub status: u16,
    pub body: String,
}

impl Answer {
    #[must_use]
    pub fn new(status: u16, body: impl Into<String>) -> Self {
        Self {
            status,
            body: body.into(),
        }
    }

    #[must_use]
    pub fn ok(body: impl Into<String>) -> Self {
        Self::new(200, body)
    }
}

#[derive(Debug)]
struct State {
    password: Option<String>,
    banned: bool,
    cookies: Vec<String>,
    routes: HashMap<String, Answer>,
    queued: HashMap<String, VecDeque<Answer>>,
    requests: Vec<Request>,
}

/// The engine. Stops when dropped.
pub struct FakeQbt {
    url: String,
    cookie_name: String,
    state: Arc<Mutex<State>>,
    server: Arc<Server>,
    thread: Option<JoinHandle<()>>,
}

static NEXT_COOKIE: AtomicU64 = AtomicU64::new(1);

impl FakeQbt {
    /// An engine that wants [`USERNAME`] and [`PASSWORD`] and answers the
    /// version and the other fixtures of a 5.2.4 engine.
    ///
    /// # Panics
    /// When no loopback port is free.
    #[must_use]
    pub fn start() -> Self {
        #[allow(clippy::expect_used)]
        let server = Arc::new(Server::http("127.0.0.1:0").expect("a free loopback port"));
        let port = server
            .server_addr()
            .to_ip()
            .map_or(0, |address| address.port());
        let mut routes = HashMap::new();
        for (path, name) in [
            ("app/version", "app_version"),
            ("app/webapiVersion", "webapi_version"),
            ("sync/maindata", "maindata_full"),
            ("torrents/info", "torrents_info"),
            ("torrents/properties", "properties"),
            ("torrents/files", "files"),
            ("torrents/trackers", "trackers"),
            ("torrents/pieceStates", "piece_states"),
            ("sync/torrentPeers", "peers"),
            ("transfer/info", "transfer_info"),
            ("log/main", "log_main"),
            ("torrents/add", "add_magnet_stopped"),
        ] {
            routes.insert(path.to_owned(), Answer::ok(fixture(name)));
        }
        let state = Arc::new(Mutex::new(State {
            password: Some(PASSWORD.to_owned()),
            banned: false,
            cookies: Vec::new(),
            routes,
            queued: HashMap::new(),
            requests: Vec::new(),
        }));
        let cookie_name = format!("QBT_SID_{port}");
        let thread = {
            let server = Arc::clone(&server);
            let state = Arc::clone(&state);
            let cookie_name = cookie_name.clone();
            std::thread::spawn(move || serve(&server, &state, &cookie_name))
        };
        Self {
            url: format!("http://127.0.0.1:{port}"),
            cookie_name,
            state,
            server,
            thread: Some(thread),
        }
    }

    #[must_use]
    pub fn url(&self) -> String {
        self.url.clone()
    }

    #[must_use]
    pub fn cookie_name(&self) -> &str {
        &self.cookie_name
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// `None` acts like "bypass authentication for clients on localhost".
    pub fn set_password(&self, password: Option<&str>) {
        self.state().password = password.map(ToOwned::to_owned);
    }

    /// Logins answer 403, as after too many wrong passwords.
    pub fn ban(&self) {
        self.state().banned = true;
    }

    /// Every issued cookie stops working, as after an engine restart.
    pub fn expire_sessions(&self) {
        self.state().cookies.clear();
    }

    /// `path` (without `/api/v2/` and query) answers `answer` from now on.
    pub fn route(&self, path: &str, answer: Answer) {
        self.state().routes.insert(path.to_owned(), answer);
    }

    /// `path` answers `answer` once, before its route.
    pub fn queue(&self, path: &str, answer: Answer) {
        self.state()
            .queued
            .entry(path.to_owned())
            .or_default()
            .push_back(answer);
    }

    #[must_use]
    pub fn requests(&self) -> Vec<Request> {
        self.state().requests.clone()
    }

    /// The requests to `path`, in order.
    #[must_use]
    pub fn requests_to(&self, path: &str) -> Vec<Request> {
        self.state()
            .requests
            .iter()
            .filter(|request| request.path == path)
            .cloned()
            .collect()
    }
}

impl Drop for FakeQbt {
    fn drop(&mut self) {
        self.server.unblock();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn serve(server: &Server, state: &Mutex<State>, cookie_name: &str) {
    for mut incoming in server.incoming_requests() {
        let url = incoming.url().to_owned();
        let (full_path, query) = url.split_once('?').unwrap_or((&url, ""));
        let path = full_path.trim_start_matches("/api/v2/").to_owned();
        let mut body = Vec::new();
        let _ = incoming.as_reader().read_to_end(&mut body);
        let headers: Vec<(String, String)> = incoming
            .headers()
            .iter()
            .map(|header| (header.field.to_string(), header.value.to_string()))
            .collect();
        let mut state = state.lock().unwrap_or_else(PoisonError::into_inner);
        let cookie = headers
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case("cookie"))
            .map(|(_, value)| value.clone())
            .unwrap_or_default();
        let authorized = state
            .cookies
            .iter()
            .any(|issued| cookie.split("; ").any(|pair| pair == issued));
        let request = Request {
            method: incoming.method().to_string(),
            path: path.clone(),
            query: query.to_owned(),
            body,
            headers,
            authorized,
        };
        let mut set_cookie = None;
        let answer = if path == "auth/login" {
            if state.banned {
                Answer::new(
                    403,
                    "Your IP address has been banned after too many failed authentication attempts.",
                )
            } else if request.param("username").as_deref() == Some(USERNAME)
                && request.param("password") == state.password
            {
                let pair = format!(
                    "{cookie_name}={:032x}",
                    NEXT_COOKIE.fetch_add(1, Ordering::Relaxed)
                );
                state.cookies.push(pair.clone());
                set_cookie = Some(pair);
                Answer::new(204, "")
            } else {
                Answer::new(401, "Unauthorized")
            }
        } else if let Some(answer) = state.queued.get_mut(&path).and_then(VecDeque::pop_front) {
            answer
        } else if state.password.is_some() && !authorized {
            Answer::new(403, "Forbidden")
        } else {
            state
                .routes
                .get(&path)
                .cloned()
                .unwrap_or_else(|| Answer::new(404, "Not Found"))
        };
        state.requests.push(request);
        drop(state);
        let mut response = Response::from_string(answer.body).with_status_code(answer.status);
        if let Some(pair) = set_cookie
            && let Ok(header) = Header::from_bytes(
                "Set-Cookie",
                format!("{pair}; HttpOnly; path=/; SameSite=Strict"),
            )
        {
            response = response.with_header(header);
        }
        let _ = incoming.respond(response);
    }
}

impl std::fmt::Debug for FakeQbt {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FakeQbt")
            .field("url", &self.url)
            .finish_non_exhaustive()
    }
}
