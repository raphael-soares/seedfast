#![allow(clippy::unwrap_used, clippy::panic, reason = "test helpers")]

use std::io::Write as _;
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::Duration;

use seedfast_core::config::Config;
use seedfast_core::control::{self, HostError, HostRequest};
use seedfast_core::engine::Engine;
use seedfast_core::model::State;
use seedfast_core::paths::Paths;
use serde_json::Value;
use tempfile::TempDir;

struct App {
    dir: TempDir,
    paths: Paths,
    engine: Engine,
    /// What the CLI asked the app's worker for.
    host: tokio::sync::Mutex<tokio::sync::mpsc::Receiver<HostRequest>>,
}

fn free_port() -> u16 {
    TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

fn paths() -> (TempDir, Paths) {
    let dir = tempfile::tempdir().unwrap();
    let paths = Paths::under(dir.path());
    (dir, paths)
}

fn seedfast(paths: &Paths, args: &[&str]) -> Output {
    seedfast_fed(paths, args, "")
}

/// Runs the CLI with `input` on its standard input.
fn seedfast_fed(paths: &Paths, args: &[&str], input: &str) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_seedfast"))
        .args(args)
        .env_clear()
        .env("HOME", &paths.home)
        .env("XDG_RUNTIME_DIR", paths.runtime_dir.as_ref().unwrap())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.as_bytes())
        .unwrap();
    child.wait_with_output().unwrap()
}

impl App {
    async fn start() -> Self {
        let (dir, paths) = paths();
        let mut config = Config::default();
        config.engine.dht = false;
        config.engine.upnp = false;
        config.engine.lsd = false;
        let mut engine = None;
        for _ in 0..20 {
            config.engine.listen_port = free_port();
            if let Ok(started) = Engine::start(&paths, &config).await {
                engine = Some(started);
                break;
            }
        }
        let engine = engine.unwrap();
        let socket = paths.control_socket();
        let served = engine.clone();
        let path = socket.clone();
        let (to_host, host) = tokio::sync::mpsc::channel(1);
        tokio::spawn(async move {
            control::serve(served, &path, Some(to_host), std::future::pending()).await
        });
        for _ in 0..100 {
            if socket.exists() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        Self {
            dir,
            paths,
            engine,
            host: tokio::sync::Mutex::new(host),
        }
    }

    async fn cli(&self, args: &[&str]) -> Output {
        self.cli_fed(args, "").await
    }

    async fn cli_fed(&self, args: &[&str], input: &str) -> Output {
        let paths = self.paths.clone();
        let args: Vec<String> = args.iter().map(|arg| (*arg).to_owned()).collect();
        let input = input.to_owned();
        tokio::task::spawn_blocking(move || {
            let args: Vec<&str> = args.iter().map(String::as_str).collect();
            seedfast_fed(&paths, &args, &input)
        })
        .await
        .unwrap()
    }

    /// The next request the CLI hands to the app's worker.
    async fn asked(&self) -> HostRequest {
        self.host.lock().await.recv().await.unwrap()
    }

    async fn list(&self) -> Vec<Value> {
        let output = self.cli(&["list", "--json"]).await;
        assert_eq!(output.status.code(), Some(0), "{output:?}");
        serde_json::from_slice::<Value>(&output.stdout)
            .unwrap()
            .as_array()
            .unwrap()
            .clone()
    }
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8(bytes.to_vec()).unwrap()
}

const MAGNET: &str = "magnet:?xt=urn:btih:dbfd0073529943ee4eb1d0e34f0645cec53be4bb&dn=sample";
const MAGNET_HASH: &str = "dbfd0073529943ee4eb1d0e34f0645cec53be4bb";

/// A two-file torrent named `album` with its files under `<root>/album`.
async fn payload(root: &Path) -> PathBuf {
    let folder = root.join("album");
    std::fs::create_dir_all(&folder).unwrap();
    for (name, seed) in [("one.bin", 7u8), ("two.bin", 13u8)] {
        let bytes: Vec<u8> = (0..300_000u32)
            .map(|i| u8::try_from((i * u32::from(seed)) % 251).unwrap())
            .collect();
        std::fs::write(folder.join(name), bytes).unwrap();
    }
    let spawner = librqbit::spawn_utils::BlockingSpawner::new(1);
    let created = librqbit::create_torrent(
        &folder,
        librqbit::CreateTorrentOptions {
            name: Some("album"),
            trackers: Vec::new(),
            piece_length: Some(16_384),
        },
        &spawner,
    )
    .await
    .unwrap();
    let file = root.join("album.torrent");
    std::fs::write(&file, created.as_bytes().unwrap()).unwrap();
    file
}

#[test]
fn not_running_exits_3() {
    let (_dir, paths) = paths();

    let output = seedfast(&paths, &["list"]);

    assert_eq!(output.status.code(), Some(3), "{output:?}");
    assert!(text(&output.stderr).contains("seedfast is not running"));
}

#[tokio::test(flavor = "multi_thread")]
async fn add_magnet_returns_hash() {
    let app = App::start().await;

    let output = app.cli(&["add", MAGNET, "--category", "Movies"]).await;

    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert_eq!(text(&output.stdout).trim(), MAGNET_HASH);
    let list = app.list().await;
    assert_eq!(list.len(), 1);
    assert_eq!(list[0]["hash"], MAGNET_HASH);
    assert_eq!(list[0]["category"], "Movies");
    let again = app.cli(&["add", MAGNET]).await;
    assert_eq!(again.status.code(), Some(2), "{again:?}");
    app.engine.stop().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn list_json_shape() {
    let app = App::start().await;
    let root = app.paths.home.join("seed");
    let file = payload(&root).await;

    let added = app
        .cli(&[
            "add",
            file.to_str().unwrap(),
            "--path",
            root.to_str().unwrap(),
        ])
        .await;
    assert_eq!(added.status.code(), Some(0), "{added:?}");
    let hash = text(&added.stdout).trim().to_owned();
    let mut listed = None;
    for _ in 0..300 {
        let list = app.list().await;
        if let Some(t) = list.into_iter().find(|t| {
            t["hash"] == hash.as_str()
                && State::parse(t["state"].as_str().unwrap()).is_complete()
                && t["progress"] == 1.0
        }) {
            listed = Some(t);
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }

    let torrent = listed.expect("the torrent never finished checking");
    assert_eq!(torrent["name"], "album");
    assert_eq!(torrent["size"], 600_000);
    assert_eq!(torrent["category"], "");
    assert_eq!(torrent["tags"], serde_json::json!([]));
    assert_eq!(torrent["save_path"], root.to_str().unwrap());
    assert!(torrent["added_on"].is_i64());
    for key in [
        "dlspeed",
        "upspeed",
        "eta",
        "ratio",
        "downloaded",
        "uploaded",
        "num_seeds",
        "num_leechs",
        "completion_on",
    ] {
        assert!(torrent.get(key).is_some(), "missing {key}: {torrent}");
    }
    let text_list = app.cli(&["list", "--filter", "state:seeding"]).await;
    assert!(
        text(&text_list.stdout).contains("100.0%"),
        "{}",
        text(&text_list.stdout)
    );
    app.engine.stop().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn hashes_resolve_and_refusals_pick_the_exit_code() {
    let app = App::start().await;
    app.cli(&["add", MAGNET]).await;

    let stop = app.cli(&["stop", "dbfd"]).await;
    let missing = app.cli(&["start", "0000"]).await;
    let delete_all = app.cli(&["delete", "all"]).await;
    let link = app.cli(&["add", "https://example.org/a.torrent"]).await;
    let bad_state = app.cli(&["list", "--filter", "state:sleeping"]).await;
    let delete = app.cli(&["delete", "dbfd0073"]).await;

    assert_eq!(stop.status.code(), Some(0), "{stop:?}");
    assert_eq!(missing.status.code(), Some(1), "{missing:?}");
    assert_eq!(delete_all.status.code(), Some(2), "{delete_all:?}");
    assert_eq!(link.status.code(), Some(2), "{link:?}");
    assert_eq!(bad_state.status.code(), Some(2), "{bad_state:?}");
    assert_eq!(delete.status.code(), Some(0), "{delete:?}");
    assert!(app.list().await.is_empty());
    app.engine.stop().await.unwrap();
}

#[test]
fn api_password_without_the_app_exits_3() {
    let (_dir, paths) = paths();

    let output = seedfast_fed(&paths, &["api-password"], "hunter2\n");

    assert_eq!(output.status.code(), Some(3), "{output:?}");
}

#[test]
fn an_empty_password_exits_2() {
    let (_dir, paths) = paths();

    let output = seedfast_fed(&paths, &["api-password"], "\n");

    assert_eq!(output.status.code(), Some(2), "{output:?}");
    assert!(text(&output.stderr).contains("The password is empty."));
}

#[test]
fn config_apply_without_the_app_exits_3() {
    let (dir, paths) = paths();
    let file = dir.path().join("partial.toml");
    std::fs::write(&file, "[api]\nenabled = true\n").unwrap();

    let output = seedfast(&paths, &["config", "apply", file.to_str().unwrap()]);
    let unreadable = seedfast(&paths, &["config", "apply", "/nonexistent/partial.toml"]);

    assert_eq!(output.status.code(), Some(3), "{output:?}");
    assert_eq!(unreadable.status.code(), Some(2), "{unreadable:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn config_apply_reports_the_unknown_keys() {
    let app = App::start().await;
    let file = app.dir.path().join("partial.toml");
    std::fs::write(&file, "[nope]\nx = 1\n").unwrap();

    let args = ["config", "apply", file.to_str().unwrap()];

    let (output, request) = tokio::join!(app.cli(&args), async {
        let HostRequest::ApplyConfig { toml, reply } = app.asked().await else {
            panic!("not a config");
        };
        reply
            .send(Err(HostError::BadRequest("Unknown settings: nope".into())))
            .unwrap();
        toml
    });

    assert_eq!(request, "[nope]\nx = 1\n");
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    assert!(text(&output.stderr).contains("Unknown settings: nope"));
    app.engine.stop().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn api_password_reaches_the_app() {
    let app = App::start().await;

    let (output, password) = tokio::join!(app.cli_fed(&["api-password"], "hunter2\n"), async {
        let HostRequest::SetApiPassword { password, reply } = app.asked().await else {
            panic!("not a password");
        };
        reply.send(Ok(())).unwrap();
        password.0
    });

    assert_eq!(password, "hunter2");
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert!(
        output.stdout.is_empty() && output.stderr.is_empty(),
        "{output:?}"
    );
    app.engine.stop().await.unwrap();
}
