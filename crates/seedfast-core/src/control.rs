//! The control socket: how `seedfast` on the shell steers the running app.
//!
//! One JSON [`Request`] per line in, one JSON [`Response`] per line out, over
//! a Unix socket the app owns ([`crate::paths::Paths::control_socket`]).

use std::io::{self, BufRead as _, Write as _};
use std::os::unix::fs::DirBuilderExt as _;
use std::os::unix::net::UnixStream as StdUnixStream;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt as _, AsyncReadExt as _, AsyncWriteExt as _, BufReader};
use tokio::net::{UnixListener, UnixStream};
use tokio::sync::{mpsc, oneshot};

use crate::engine::{AddRequest, AddSource, Engine, EngineError};
use crate::model::{Filter, Torrent};

/// A request line longer than this is refused; it leaves room for a large
/// `.torrent` as hex.
const MAX_LINE: u64 = 64 * 1024 * 1024;

#[derive(Debug, thiserror::Error)]
pub enum ControlError {
    #[error("seedfast is not running")]
    NotRunning,
    #[error("another seedfast is already listening on {0}")]
    InUse(PathBuf),
    #[error("seedfast closed the connection without answering")]
    Closed,
    #[error("seedfast did not answer in time")]
    TimedOut,
    #[error(transparent)]
    Io(#[from] io::Error),
    #[error("seedfast sent something unreadable: {0}")]
    Json(#[from] serde_json::Error),
}

/// What to add.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind", content = "value")]
pub enum Target {
    Magnet(String),
    /// A `.torrent` file's bytes as lowercase hex.
    File(String),
}

impl Target {
    #[must_use]
    pub fn from_file_bytes(bytes: &[u8]) -> Self {
        Self::File(hex::encode(bytes))
    }
}

/// A secret on the wire: it serializes as the plain string and `Debug`
/// prints `"***"`, so it never reaches a log.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Hidden(pub String);

impl std::fmt::Debug for Hidden {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("\"***\"")
    }
}

/// What only the app's worker can do.
#[derive(Debug)]
pub enum HostRequest {
    /// The reply's error is the text to show.
    SetApiPassword {
        password: Hidden,
        reply: oneshot::Sender<Result<(), String>>,
    },
    ApplyConfig {
        toml: String,
        reply: oneshot::Sender<Result<(), HostError>>,
    },
}

/// Why the worker refused; each carries the text to show.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HostError {
    BadRequest(String),
    Failed(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "command")]
pub enum Request {
    /// The torrents matching `filter`, as [`torrent_json`] shapes them.
    List {
        #[serde(default)]
        filter: Filter,
    },
    /// Answers `{"hash": ...}`. `save_path` is absolute; without it the
    /// category's folder is used.
    Add {
        target: Target,
        #[serde(default)]
        category: Option<String>,
        #[serde(default)]
        save_path: Option<PathBuf>,
    },
    /// Hashes are full, lowercase and exact.
    Start {
        hashes: Vec<String>,
    },
    Stop {
        hashes: Vec<String>,
    },
    /// Answers `{"warning": ...}`, with a text when some files stayed.
    Delete {
        hashes: Vec<String>,
        with_files: bool,
    },
    /// An empty category removes it.
    SetCategory {
        hashes: Vec<String>,
        category: String,
    },
    /// Keeps the API password in the keyring and restarts the API.
    ApiPassword {
        password: Hidden,
    },
    /// A partial `config.toml` as text, laid over the settings in use.
    ApplyConfig {
        toml: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorKind {
    BadRequest,
    NotFound,
    Engine,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "status", content = "data")]
pub enum Response {
    Ok(Value),
    Err { kind: ErrorKind, message: String },
}

/// One torrent as the control socket lists it. Names follow qBittorrent's;
/// times are Unix seconds.
#[must_use]
pub fn torrent_json(torrent: &Torrent) -> Value {
    json!({
        "hash": torrent.hash,
        "name": torrent.name,
        "progress": torrent.progress,
        "state": torrent.state.as_str(),
        "size": torrent.size,
        "downloaded": torrent.downloaded,
        "uploaded": torrent.uploaded,
        "dlspeed": torrent.dlspeed,
        "upspeed": torrent.upspeed,
        "eta": torrent.eta,
        "ratio": torrent.ratio,
        "num_seeds": torrent.num_seeds,
        "num_leechs": torrent.num_leechs,
        "category": torrent.category,
        "tags": torrent.tags,
        "save_path": torrent.save_path,
        "added_on": torrent.added_on.as_second(),
        "completion_on": torrent.completion_on.map(jiff::Timestamp::as_second),
        "last_activity": torrent.last_activity.map(jiff::Timestamp::as_second),
    })
}

/// Asks the app on `socket` and waits for its answer.
///
/// # Errors
/// [`ControlError::NotRunning`] when nothing listens on `socket`; the
/// connection or the answer is broken otherwise.
pub fn call(socket: &Path, request: &Request) -> Result<Response, ControlError> {
    exchange(socket, request, None)
}

/// Like [`call`], giving up after `wait`.
///
/// # Errors
/// As [`call`], and [`ControlError::TimedOut`] when no answer came in time.
pub fn call_within(
    socket: &Path,
    request: &Request,
    wait: Duration,
) -> Result<Response, ControlError> {
    exchange(socket, request, Some(wait)).map_err(|err| match err {
        ControlError::Io(err)
            if matches!(
                err.kind(),
                io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
            ) =>
        {
            ControlError::TimedOut
        }
        other => other,
    })
}

fn exchange(
    socket: &Path,
    request: &Request,
    wait: Option<Duration>,
) -> Result<Response, ControlError> {
    let mut stream = StdUnixStream::connect(socket).map_err(|err| match err.kind() {
        io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused => ControlError::NotRunning,
        _ => ControlError::Io(err),
    })?;
    stream.set_read_timeout(wait)?;
    stream.set_write_timeout(wait)?;
    let mut line = serde_json::to_vec(request)?;
    line.push(b'\n');
    stream.write_all(&line)?;
    line.clear();
    io::BufReader::new(&stream).read_until(b'\n', &mut line)?;
    if line.is_empty() {
        return Err(ControlError::Closed);
    }
    Ok(serde_json::from_slice(&line)?)
}

/// Answers requests on `socket` until `shutdown` completes, then removes the
/// socket. The socket's folder is created private to the user. Without a
/// `host`, the requests only the app's worker can do are refused.
///
/// # Errors
/// The socket cannot be created, another app holds it, or accepting fails.
pub async fn serve(
    engine: Engine,
    socket: &Path,
    host: Option<mpsc::Sender<HostRequest>>,
    shutdown: impl Future<Output = ()>,
) -> Result<(), ControlError> {
    let listener = bind(socket)?;
    tokio::pin!(shutdown);
    let result = loop {
        tokio::select! {
            () = &mut shutdown => break Ok(()),
            accepted = listener.accept() => match accepted {
                Ok((stream, _)) => {
                    tokio::spawn(connection(engine.clone(), host.clone(), stream));
                }
                Err(err) => break Err(ControlError::Io(err)),
            },
        }
    };
    let _ = std::fs::remove_file(socket);
    result
}

fn bind(socket: &Path) -> Result<UnixListener, ControlError> {
    if let Some(parent) = socket.parent() {
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(parent)?;
    }
    match StdUnixStream::connect(socket) {
        Ok(_) => return Err(ControlError::InUse(socket.to_owned())),
        Err(err) if err.kind() == io::ErrorKind::NotFound => {}
        Err(_) => std::fs::remove_file(socket)?,
    }
    Ok(UnixListener::bind(socket)?)
}

async fn connection(engine: Engine, host: Option<mpsc::Sender<HostRequest>>, stream: UnixStream) {
    let (read, mut write) = stream.into_split();
    let mut reader = BufReader::new(read);
    let mut line = Vec::new();
    loop {
        line.clear();
        let Ok(read) = (&mut reader)
            .take(MAX_LINE)
            .read_until(b'\n', &mut line)
            .await
        else {
            return;
        };
        if read == 0 {
            return;
        }
        let too_long = read as u64 >= MAX_LINE && line.last() != Some(&b'\n');
        let response = if too_long {
            refuse(ErrorKind::BadRequest, "The request is too long.".to_owned())
        } else if line.trim_ascii().is_empty() {
            continue;
        } else {
            match serde_json::from_slice::<Request>(&line) {
                Ok(request) => answer(&engine, host.as_ref(), request).await,
                Err(err) => refuse(ErrorKind::BadRequest, format!("Not a valid request: {err}")),
            }
        };
        let Ok(mut bytes) = serde_json::to_vec(&response) else {
            return;
        };
        bytes.push(b'\n');
        if write.write_all(&bytes).await.is_err() || too_long {
            return;
        }
    }
}

fn refuse(kind: ErrorKind, message: String) -> Response {
    Response::Err { kind, message }
}

fn engine_failure(err: &EngineError) -> Response {
    let kind = match err {
        EngineError::Invalid(_) | EngineError::Exists(_) => ErrorKind::BadRequest,
        EngineError::NotFound(_) => ErrorKind::NotFound,
        _ => ErrorKind::Engine,
    };
    refuse(kind, err.to_string())
}

/// Hands `make`'s request to the worker and waits for its reply. `None`
/// when there is no worker or it went away.
async fn hosted<T>(
    host: Option<&mpsc::Sender<HostRequest>>,
    make: impl FnOnce(oneshot::Sender<T>) -> HostRequest,
) -> Option<T> {
    let (reply, answer) = oneshot::channel();
    host?.send(make(reply)).await.ok()?;
    answer.await.ok()
}

fn host_answer(result: Option<Result<(), HostError>>) -> Response {
    match result {
        Some(Ok(())) => Response::Ok(Value::Null),
        Some(Err(HostError::BadRequest(message))) => refuse(ErrorKind::BadRequest, message),
        Some(Err(HostError::Failed(message))) => refuse(ErrorKind::Engine, message),
        None => refuse(ErrorKind::Engine, "Not available here.".to_owned()),
    }
}

async fn answer(
    engine: &Engine,
    host: Option<&mpsc::Sender<HostRequest>>,
    request: Request,
) -> Response {
    match request {
        Request::ApiPassword { password } => {
            if password.0.is_empty() {
                return refuse(ErrorKind::BadRequest, "The password is empty.".to_owned());
            }
            let result = hosted(host, |reply| HostRequest::SetApiPassword {
                password,
                reply,
            })
            .await
            .map(|saved| saved.map_err(HostError::Failed));
            host_answer(result)
        }
        Request::ApplyConfig { toml } => {
            host_answer(hosted(host, |reply| HostRequest::ApplyConfig { toml, reply }).await)
        }
        Request::List { filter } => {
            let mut torrents: Vec<Torrent> = engine
                .snapshot()
                .torrents
                .into_iter()
                .filter(|torrent| filter.matches(torrent))
                .collect();
            torrents.sort_by(|a, b| (a.added_on, &a.hash).cmp(&(b.added_on, &b.hash)));
            Response::Ok(torrents.iter().map(torrent_json).collect())
        }
        Request::Add {
            target,
            category,
            save_path,
        } => {
            let source = match target {
                Target::Magnet(uri) => AddSource::Magnet(uri),
                Target::File(text) => match hex::decode(text) {
                    Ok(bytes) => AddSource::Bytes(bytes),
                    Err(err) => {
                        return refuse(
                            ErrorKind::BadRequest,
                            format!("The torrent file is not hex: {err}"),
                        );
                    }
                },
            };
            if save_path.as_ref().is_some_and(|path| !path.is_absolute()) {
                return refuse(
                    ErrorKind::BadRequest,
                    "The save path must be absolute.".to_owned(),
                );
            }
            let mut add = AddRequest::new(source);
            add.category = category.unwrap_or_default();
            add.save_path = save_path;
            match engine.add(add).await {
                Ok(hash) => Response::Ok(json!({ "hash": hash })),
                Err(err) => engine_failure(&err),
            }
        }
        Request::Start { hashes } => done(engine.start_torrents(&hashes).await),
        Request::Stop { hashes } => done(engine.stop_torrents(&hashes).await),
        Request::Delete { hashes, with_files } => match engine.delete(&hashes, with_files).await {
            Ok(warning) => Response::Ok(json!({ "warning": warning })),
            Err(err) => engine_failure(&err),
        },
        Request::SetCategory { hashes, category } => {
            if let Some(unknown) = hashes.iter().find(|hash| !engine.lookup(hash)) {
                return engine_failure(&EngineError::NotFound(unknown.clone()));
            }
            done(engine.set_category(&hashes, &category))
        }
    }
}

fn done(result: Result<(), EngineError>) -> Response {
    match result {
        Ok(()) => Response::Ok(Value::Null),
        Err(err) => engine_failure(&err),
    }
}

#[cfg(test)]
mod tests {
    use crate::model::{State, StateFilter};

    use super::*;

    fn round_trip(request: &Request) -> Request {
        let line = serde_json::to_string(request).unwrap();
        assert!(!line.contains('\n'));
        serde_json::from_str(&line).unwrap()
    }

    #[test]
    fn every_request_survives_a_line() {
        let hashes = vec!["ab".repeat(20)];
        let requests = [
            Request::List {
                filter: Filter::State(StateFilter::Seeding),
            },
            Request::List {
                filter: Filter::Category("Games/Switch".into()),
            },
            Request::Add {
                target: Target::Magnet("magnet:?xt=urn:btih:abc".into()),
                category: Some("Movies".into()),
                save_path: Some("/srv/in".into()),
            },
            Request::Add {
                target: Target::from_file_bytes(b"d4:infod4:name1:aee"),
                category: None,
                save_path: None,
            },
            Request::Start {
                hashes: hashes.clone(),
            },
            Request::Stop {
                hashes: hashes.clone(),
            },
            Request::Delete {
                hashes: hashes.clone(),
                with_files: true,
            },
            Request::SetCategory {
                hashes,
                category: String::new(),
            },
            Request::ApiPassword {
                password: Hidden("hunter2".into()),
            },
            Request::ApplyConfig {
                toml: "[adding]\nskip_patterns = [\"*.scr\"]\n".into(),
            },
        ];

        for request in &requests {
            assert_eq!(&round_trip(request), request);
        }
    }

    #[test]
    fn the_wire_shape_is_tagged_by_command() {
        let request: Request =
            serde_json::from_str(r#"{"command":"delete","hashes":["a"],"with_files":false}"#)
                .unwrap();
        assert_eq!(
            request,
            Request::Delete {
                hashes: vec!["a".into()],
                with_files: false
            }
        );
        let list: Request = serde_json::from_str(r#"{"command":"list"}"#).unwrap();
        assert_eq!(
            list,
            Request::List {
                filter: Filter::All
            }
        );
    }

    #[test]
    fn debug_never_prints_the_password() {
        let request = Request::ApiPassword {
            password: Hidden("hunter2".into()),
        };

        let printed = format!("{request:?}");

        assert!(!printed.contains("hunter2"), "{printed}");
        assert_eq!(
            serde_json::to_value(&request).unwrap(),
            json!({"command": "api_password", "password": "hunter2"})
        );
    }

    #[test]
    fn responses_survive_a_line() {
        for response in [
            Response::Ok(json!([{"hash": "a"}])),
            Response::Ok(Value::Null),
            Response::Err {
                kind: ErrorKind::NotFound,
                message: "No torrent".into(),
            },
        ] {
            let line = serde_json::to_string(&response).unwrap();
            assert_eq!(serde_json::from_str::<Response>(&line).unwrap(), response);
        }
        assert_eq!(
            serde_json::to_value(Response::Err {
                kind: ErrorKind::BadRequest,
                message: "x".into()
            })
            .unwrap(),
            json!({"status": "err", "data": {"kind": "bad_request", "message": "x"}})
        );
    }

    #[test]
    fn a_torrent_lists_with_qbittorrent_names() {
        let torrent = Torrent {
            hash: "ab".repeat(20),
            name: "album".into(),
            state: State::StalledUp,
            progress: 1.0,
            tags: vec!["a".into()],
            ..Torrent::default()
        };

        let value = torrent_json(&torrent);

        assert_eq!(value["state"], "stalledUP");
        assert_eq!(value["progress"], 1.0);
        assert_eq!(value["tags"], json!(["a"]));
        assert_eq!(value["eta"], Value::Null);
        assert_eq!(value["completion_on"], Value::Null);
    }

    #[test]
    fn no_socket_means_not_running() {
        let dir = tempfile::tempdir().unwrap();

        let err = call(
            &dir.path().join("missing.sock"),
            &Request::List {
                filter: Filter::All,
            },
        )
        .unwrap_err();

        assert!(matches!(err, ControlError::NotRunning), "{err:?}");
    }

    #[test]
    fn a_dead_socket_file_means_not_running() {
        let dir = tempfile::tempdir().unwrap();
        let socket = dir.path().join("control.sock");
        drop(std::os::unix::net::UnixListener::bind(&socket).unwrap());

        let err = call(
            &socket,
            &Request::List {
                filter: Filter::All,
            },
        )
        .unwrap_err();

        assert!(matches!(err, ControlError::NotRunning), "{err:?}");
    }
}
