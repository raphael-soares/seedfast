#![allow(clippy::unwrap_used, clippy::panic, reason = "test helpers")]

use std::net::{SocketAddr, TcpListener};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use axum::Router;
use axum::body::{Body, to_bytes};
use axum::extract::ConnectInfo;
use axum::http::header::{CONTENT_TYPE, COOKIE, SET_COOKIE};
use axum::http::{Request, StatusCode};
use seedfast_api::{router, router_with_clock};
use seedfast_core::config::Config;
use seedfast_core::engine::{AddSource, Engine, EngineError};
use seedfast_core::model::{State, Torrent};
use seedfast_core::paths::Paths;
use serde_json::Value;
use tempfile::TempDir;
use tower::ServiceExt;

const PASSWORD: &str = "s3cret";
const BOUNDARY: &str = "----seedfast";

struct Rig {
    node: TempDir,
    engine: Engine,
    router: Router,
    cookie: String,
    elapsed: Arc<AtomicU64>,
}

const CLIENT: &str = "192.0.2.10:40000";
const OTHER_CLIENT: &str = "192.0.2.11:40000";

fn from(peer: &str, mut request: Request<Body>) -> Request<Body> {
    let peer: SocketAddr = peer.parse().unwrap();
    request.extensions_mut().insert(ConnectInfo(peer));
    request
}

fn free_port() -> u16 {
    TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

async fn rig() -> Rig {
    let node = tempfile::tempdir().unwrap();
    let paths = Paths::under(node.path());
    let mut config = Config::default();
    config.engine.dht = false;
    config.engine.upnp = false;
    config.engine.lsd = false;
    let engine = 'started: {
        for _ in 0..20 {
            config.engine.listen_port = free_port();
            match Engine::start(&paths, &config).await {
                Err(EngineError::Start(why)) if why.contains("in use") => {}
                started => break 'started started.unwrap(),
            }
        }
        panic!("no free port");
    };
    let start = Instant::now();
    let elapsed = Arc::new(AtomicU64::new(0));
    let clock = Arc::clone(&elapsed);
    let router = router_with_clock(
        engine.clone(),
        "admin".to_owned(),
        Some(PASSWORD.to_owned()),
        move || start + Duration::from_secs(clock.load(Ordering::Relaxed)),
    );
    let mut rig = Rig {
        node,
        engine,
        router,
        cookie: String::new(),
        elapsed,
    };
    let login = rig
        .send(
            Request::post("/api/v2/auth/login")
                .header(CONTENT_TYPE, "application/x-www-form-urlencoded")
                .body(Body::from(format!("username=admin&password={PASSWORD}")))
                .unwrap(),
        )
        .await;
    assert_eq!(login.body, "Ok.");
    rig.cookie = login.cookie.unwrap();
    rig
}

struct Reply {
    status: StatusCode,
    body: String,
    cookie: Option<String>,
}

impl Reply {
    fn json(&self) -> Value {
        serde_json::from_str(&self.body).unwrap()
    }
}

impl Rig {
    async fn send(&self, request: Request<Body>) -> Reply {
        self.send_from(CLIENT, request).await
    }

    async fn send_from(&self, peer: &str, request: Request<Body>) -> Reply {
        let response = self
            .router
            .clone()
            .oneshot(from(peer, request))
            .await
            .unwrap();
        let status = response.status();
        let cookie = response.headers().get(SET_COOKIE).map(|value| {
            value
                .to_str()
                .unwrap()
                .split(';')
                .next()
                .unwrap()
                .to_owned()
        });
        let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        Reply {
            status,
            body: String::from_utf8(body.to_vec()).unwrap(),
            cookie,
        }
    }

    async fn login_from(&self, peer: &str, password: &str) -> Reply {
        self.send_from(
            peer,
            Request::post("/api/v2/auth/login")
                .header(CONTENT_TYPE, "application/x-www-form-urlencoded")
                .body(Body::from(format!("username=admin&password={password}")))
                .unwrap(),
        )
        .await
    }

    fn pass(&self, time: Duration) {
        self.elapsed.fetch_add(time.as_secs(), Ordering::Relaxed);
    }

    async fn get(&self, uri: &str) -> Reply {
        self.send(
            Request::get(format!("/api/v2/{uri}"))
                .header(COOKIE, &self.cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
    }

    async fn post(&self, path: &str, form: &str) -> Reply {
        self.send(
            Request::post(format!("/api/v2/{path}"))
                .header(COOKIE, &self.cookie)
                .header(CONTENT_TYPE, "application/x-www-form-urlencoded")
                .body(Body::from(form.to_owned()))
                .unwrap(),
        )
        .await
    }

    async fn upload(&self, torrent: &[u8], fields: &[(&str, &str)]) -> Reply {
        let mut body = Vec::new();
        for (name, value) in fields {
            body.extend_from_slice(
                format!(
                    "--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n"
                )
                .as_bytes(),
            );
        }
        body.extend_from_slice(
            format!(
                "--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"torrents\"; filename=\"album.torrent\"\r\nContent-Type: application/x-bittorrent\r\n\r\n"
            )
            .as_bytes(),
        );
        body.extend_from_slice(torrent);
        body.extend_from_slice(format!("\r\n--{BOUNDARY}--\r\n").as_bytes());
        self.send(
            Request::post("/api/v2/torrents/add")
                .header(COOKIE, &self.cookie)
                .header(
                    CONTENT_TYPE,
                    format!("multipart/form-data; boundary={BOUNDARY}"),
                )
                .body(Body::from(body))
                .unwrap(),
        )
        .await
    }

    async fn finish(self) {
        self.engine.stop().await.unwrap();
    }

    fn seed_root(&self) -> PathBuf {
        self.node.path().join("seed")
    }

    /// Adds the two-file `album` torrent through the API, already on disk
    /// under `seed_root`, and waits for the engine to call it seeding.
    async fn add_album(&self) -> String {
        let root = self.seed_root();
        let bytes = payload(&root).await;
        let hash = AddSource::Bytes(bytes.clone()).info_hash().unwrap();
        let save = root.to_string_lossy().into_owned();
        let reply = self
            .upload(&bytes, &[("savepath", &save), ("category", "Movies")])
            .await;
        assert_eq!(reply.body, "Ok.");
        until(&self.engine, &hash, seeding).await;
        hash
    }
}

/// A two-file torrent named `album` with its files under `<root>/album`.
async fn payload(root: &Path) -> Vec<u8> {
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
    created.as_bytes().unwrap().to_vec()
}

async fn until(engine: &Engine, hash: &str, done: impl Fn(&Torrent) -> bool) -> Torrent {
    for _ in 0..300 {
        if let Some(t) = engine
            .snapshot()
            .torrents
            .into_iter()
            .find(|t| t.hash == hash)
            && done(&t)
        {
            return t;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("timed out: {:?}", engine.snapshot().torrents);
}

fn seeding(t: &Torrent) -> bool {
    t.state.is_complete() && t.state != State::CheckingUp
}

fn magnet(hash: &str, name: &str) -> String {
    format!("urls=magnet%3A%3Fxt%3Durn%3Abtih%3A{hash}%26dn%3D{name}")
}

fn hashes(rows: &Value) -> Vec<&str> {
    rows.as_array()
        .unwrap()
        .iter()
        .map(|row| row["hash"].as_str().unwrap())
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn login_sets_sid_and_wrong_password_is_fails_body() {
    let rig = rig().await;
    assert!(rig.cookie.starts_with("SID="));

    let wrong = rig.post("auth/login", "username=admin&password=nope").await;
    let other_user = rig
        .post("auth/login", &format!("username=root&password={PASSWORD}"))
        .await;

    for reply in [wrong, other_user] {
        assert_eq!(
            (reply.status, reply.body.as_str()),
            (StatusCode::OK, "Fails.")
        );
        assert!(reply.cookie.is_none());
    }
    assert_eq!(rig.get("app/version").await.body, "v5.0.0");
    assert_eq!(rig.get("app/webapiVersion").await.body, "2.11.0");
    rig.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn five_failed_logins_ban_the_address_for_an_hour() {
    let rig = rig().await;

    for _ in 0..5 {
        let failed = rig.login_from(OTHER_CLIENT, "nope").await;
        assert_eq!(failed.body, "Fails.");
    }
    let banned = rig.login_from(OTHER_CLIENT, PASSWORD).await;
    let elsewhere = rig.login_from(CLIENT, PASSWORD).await;
    rig.pass(Duration::from_secs(3599));
    let still_banned = rig.login_from(OTHER_CLIENT, PASSWORD).await;
    rig.pass(Duration::from_secs(1));
    let released = rig.login_from(OTHER_CLIENT, PASSWORD).await;

    assert_eq!(banned.status, StatusCode::FORBIDDEN);
    assert!(banned.body.starts_with("Your IP address has been banned"));
    assert!(banned.cookie.is_none());
    assert_eq!(elsewhere.body, "Ok.");
    assert_eq!(still_banned.status, StatusCode::FORBIDDEN);
    assert_eq!(released.body, "Ok.");
    rig.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_good_login_resets_the_failure_count() {
    let rig = rig().await;

    for _ in 0..4 {
        rig.login_from(OTHER_CLIENT, "nope").await;
    }
    let good = rig.login_from(OTHER_CLIENT, PASSWORD).await;
    for _ in 0..4 {
        rig.login_from(OTHER_CLIENT, "nope").await;
    }
    let after = rig.login_from(OTHER_CLIENT, PASSWORD).await;

    assert_eq!(good.body, "Ok.");
    assert_eq!(after.body, "Ok.");
    rig.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn unauthenticated_is_403() {
    let rig = rig().await;

    for (method, uri) in [
        ("GET", "/api/v2/app/webapiVersion"),
        ("GET", "/api/v2/torrents/info"),
        ("POST", "/api/v2/torrents/delete"),
        ("GET", "/api/v2/nothing/here"),
    ] {
        for cookie in [None, Some("SID=0123456789abcdef"), Some("other=1")] {
            let mut request = Request::builder().method(method).uri(uri);
            if let Some(cookie) = cookie {
                request = request.header(COOKIE, cookie);
            }
            let reply = rig.send(request.body(Body::empty()).unwrap()).await;
            assert_eq!(
                reply.status,
                StatusCode::FORBIDDEN,
                "{method} {uri} {cookie:?}"
            );
        }
    }
    rig.post("auth/logout", "").await;
    assert_eq!(rig.get("app/version").await.status, StatusCode::FORBIDDEN);
    rig.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn no_password_means_nobody_logs_in() {
    let rig = rig().await;
    let closed = router(rig.engine.clone(), "admin".to_owned(), None);

    let response = closed
        .oneshot(from(
            CLIENT,
            Request::post("/api/v2/auth/login")
                .header(CONTENT_TYPE, "application/x-www-form-urlencoded")
                .body(Body::from("username=admin&password="))
                .unwrap(),
        ))
        .await
        .unwrap();

    let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
    assert_eq!(&body[..], b"Fails.");
    rig.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn radarr_add_magnet_then_info_shows_meta_dl_in_category() {
    let rig = rig().await;
    let hash = "a".repeat(40);

    let added = rig
        .post(
            "torrents/add",
            &format!(
                "{}&category=Movies&stopped=false&sequentialDownload=true",
                magnet(&hash, "Film")
            ),
        )
        .await;
    let info = rig.get("torrents/info?category=Movies").await.json();

    assert_eq!(added.body, "Ok.");
    assert_eq!(hashes(&info), [hash.as_str()]);
    assert_eq!(info[0]["state"], "metaDL");
    assert_eq!(info[0]["category"], "Movies");
    assert_eq!(info[0]["name"], "Film");
    assert_eq!(
        rig.get(&format!("torrents/properties?hash={hash}"))
            .await
            .status,
        StatusCode::OK
    );
    assert_eq!(
        rig.get(&format!("torrents/files?hash={hash}")).await.json(),
        serde_json::json!([])
    );
    assert!(rig.get("torrents/categories").await.json()["Movies"].is_object());
    rig.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn adding_a_known_magnet_fails_without_touching_the_first() {
    let rig = rig().await;
    let hash = "b".repeat(40);
    rig.post(
        "torrents/add",
        &format!("{}&category=Movies", magnet(&hash, "One")),
    )
    .await;

    let again = rig
        .post(
            "torrents/add",
            &format!("{}&category=TV", magnet(&hash, "Two")),
        )
        .await;

    assert_eq!(again.body, "Fails.");
    let info = rig.get("torrents/info").await.json();
    assert_eq!(info[0]["category"], "Movies");
    rig.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn info_filters_by_category() {
    let rig = rig().await;
    let (movie, show, loose) = ("1".repeat(40), "2".repeat(40), "3".repeat(40));
    rig.post(
        "torrents/add",
        &format!("{}&category=Movies", magnet(&movie, "b")),
    )
    .await;
    rig.post(
        "torrents/add",
        &format!("{}&category=TV", magnet(&show, "a")),
    )
    .await;
    rig.post("torrents/add", &magnet(&loose, "c")).await;

    let tv = rig.get("torrents/info?category=TV").await.json();
    let uncategorised = rig.get("torrents/info?category=").await.json();
    let named = rig
        .get(&format!(
            "torrents/info?hashes={movie}|{loose}&sort=name&reverse=true"
        ))
        .await
        .json();
    let first = rig
        .get("torrents/info?sort=name&limit=1&offset=1")
        .await
        .json();
    let stopped = rig.get("torrents/info?filter=stopped").await.json();
    let downloading = rig
        .get("torrents/info?filter=downloading&category=Movies")
        .await
        .json();

    assert_eq!(hashes(&tv), [show.as_str()]);
    assert_eq!(hashes(&uncategorised), [loose.as_str()]);
    assert_eq!(hashes(&named), [loose.as_str(), movie.as_str()]);
    assert_eq!(hashes(&first), [movie.as_str()]);
    assert!(hashes(&stopped).is_empty());
    assert_eq!(hashes(&downloading), [movie.as_str()]);
    assert_eq!(
        rig.get("torrents/info")
            .await
            .json()
            .as_array()
            .unwrap()
            .len(),
        3
    );
    rig.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn categories_round_trip_and_removal_clears_torrents() {
    let rig = rig().await;
    let hash = "4".repeat(40);
    let save = rig.node.path().join("tv");
    let created = rig
        .post(
            "torrents/createCategory",
            &format!("category=TV&savePath={}", save.display()),
        )
        .await;
    let again = rig.post("torrents/createCategory", "category=TV").await;
    rig.post(
        "torrents/add",
        &format!("{}&category=TV", magnet(&hash, "Show")),
    )
    .await;

    let listed = rig.get("torrents/categories").await.json();
    let unknown = rig
        .post(
            "torrents/setCategory",
            &format!("hashes={hash}&category=Nope"),
        )
        .await;
    let edited = rig
        .post(
            "torrents/editCategory",
            &format!("category=TV&savePath={}", save.join("x").display()),
        )
        .await;
    let relisted = rig.get("torrents/categories").await.json();
    rig.post("torrents/removeCategories", "categories=TV").await;
    let after = rig.get("torrents/info").await.json();

    assert_eq!(created.body, "Ok.");
    assert_eq!(again.status, StatusCode::CONFLICT);
    assert_eq!(listed["TV"]["savePath"], save.to_string_lossy().as_ref());
    assert_eq!(unknown.status, StatusCode::CONFLICT);
    assert_eq!(edited.body, "Ok.");
    assert_eq!(
        relisted["TV"]["savePath"],
        save.join("x").to_string_lossy().as_ref()
    );
    assert_eq!(
        rig.get("torrents/categories").await.json(),
        serde_json::json!({})
    );
    assert_eq!(after[0]["category"], "");
    rig.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn tags_add_and_remove() {
    let rig = rig().await;
    let hash = "5".repeat(40);
    rig.post("torrents/add", &format!("{}&tags=a,b", magnet(&hash, "t")))
        .await;

    rig.post("torrents/addTags", &format!("hashes={hash}&tags=c"))
        .await;
    rig.post("torrents/removeTags", &format!("hashes={hash}&tags=a"))
        .await;

    let info = rig.get("torrents/info?tag=c").await.json();
    assert_eq!(info[0]["tags"], "b, c");
    assert_eq!(
        rig.get("torrents/tags").await.json(),
        serde_json::json!(["b", "c"])
    );
    rig.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_created_tag_lists_without_a_torrent_and_survives_a_restart() {
    let rig = rig().await;

    let created = rig
        .post("torrents/createTags", "tags=stalled, library,,")
        .await;

    assert_eq!(created.body, "Ok.");
    assert_eq!(
        rig.get("torrents/tags").await.json(),
        serde_json::json!(["library", "stalled"])
    );
    rig.engine.stop().await.unwrap();
    let mut config = Config::default();
    config.engine.dht = false;
    config.engine.upnp = false;
    config.engine.lsd = false;
    config.engine.listen_port = free_port();
    let again = Engine::start(&Paths::under(rig.node.path()), &config)
        .await
        .unwrap();
    assert_eq!(again.snapshot().tags, ["library", "stalled"]);
    again.stop().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn deleting_a_tag_takes_it_off_torrents() {
    let rig = rig().await;
    let hash = "6".repeat(40);
    rig.post(
        "torrents/add",
        &format!("{}&tags=old,kept", magnet(&hash, "t")),
    )
    .await;

    let deleted = rig.post("torrents/deleteTags", "tags=old").await;

    assert_eq!(deleted.body, "Ok.");
    assert_eq!(rig.get("torrents/info").await.json()[0]["tags"], "kept");
    assert_eq!(
        rig.get("torrents/tags").await.json(),
        serde_json::json!(["kept"])
    );
    rig.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn transfer_info_has_the_status_and_speeds() {
    let rig = rig().await;

    let info = rig.get("transfer/info").await.json();
    let anonymous = rig
        .send(
            Request::get("/api/v2/transfer/info")
                .body(Body::empty())
                .unwrap(),
        )
        .await;

    assert_eq!(info["connection_status"], "connected");
    let mut keys: Vec<&str> = info
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    keys.sort_unstable();
    assert_eq!(
        keys,
        [
            "connection_status",
            "dht_nodes",
            "dl_info_data",
            "dl_info_speed",
            "up_info_data",
            "up_info_speed"
        ]
    );
    for key in &keys[1..] {
        assert!(info[*key].is_u64(), "{key} is {}", info[*key]);
    }
    assert_eq!(anonymous.status, StatusCode::FORBIDDEN);
    rig.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn set_location_moves_data() {
    let rig = rig().await;
    let hash = rig.add_album().await;
    let moved = rig.node.path().join("moved");

    let reply = rig
        .post(
            "torrents/setLocation",
            &format!("hashes={hash}&location={}", moved.display()),
        )
        .await;

    assert_eq!(reply.body, "Ok.");
    let after = until(&rig.engine, &hash, |t| seeding(t) && t.save_path == moved).await;
    assert_eq!(after.save_path, moved);
    assert!(moved.join("album/one.bin").exists());
    assert!(!rig.seed_root().join("album").exists());
    let info = rig.get("torrents/info").await.json();
    assert_eq!(info[0]["save_path"], moved.to_string_lossy().as_ref());
    assert_eq!(
        info[0]["content_path"],
        moved.join("album").to_string_lossy().as_ref()
    );
    rig.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn delete_with_files() {
    let rig = rig().await;
    let hash = rig.add_album().await;

    let reply = rig
        .post(
            "torrents/delete",
            &format!("hashes={hash}&deleteFiles=true"),
        )
        .await;

    assert_eq!(reply.body, "Ok.");
    assert_eq!(rig.get("torrents/info").await.json(), serde_json::json!([]));
    assert!(!rig.seed_root().join("album/one.bin").exists());
    rig.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn delete_without_files_keeps_them() {
    let rig = rig().await;
    let hash = rig.add_album().await;

    rig.post(
        "torrents/delete",
        &format!("hashes={hash}&deleteFiles=false"),
    )
    .await;

    assert_eq!(rig.get("torrents/info").await.json(), serde_json::json!([]));
    assert!(rig.seed_root().join("album/one.bin").exists());
    rig.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn file_prio_zero_skips() {
    let rig = rig().await;
    let hash = rig.add_album().await;

    let before = rig.get(&format!("torrents/files?hash={hash}")).await.json();
    let skipped = rig
        .post("torrents/filePrio", &format!("hash={hash}&id=1&priority=0"))
        .await;
    let after = rig.get(&format!("torrents/files?hash={hash}")).await.json();
    let engine_wanted: Vec<bool> = rig.engine.files(&hash).iter().map(|f| f.wanted).collect();
    let missing = rig
        .post("torrents/filePrio", &format!("hash={hash}&id=9&priority=0"))
        .await;
    rig.post("torrents/filePrio", &format!("hash={hash}&id=1&priority=1"))
        .await;
    let restored = rig.get(&format!("torrents/files?hash={hash}")).await.json();

    let by_index = |rows: &Value| -> Vec<(u64, u64)> {
        let mut rows: Vec<_> = rows
            .as_array()
            .unwrap()
            .iter()
            .map(|row| {
                (
                    row["index"].as_u64().unwrap(),
                    row["priority"].as_u64().unwrap(),
                )
            })
            .collect();
        rows.sort_unstable();
        rows
    };
    let mut names: Vec<_> = before
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["name"].as_str().unwrap())
        .collect();
    names.sort_unstable();
    assert_eq!(skipped.body, "Ok.");
    assert_eq!(names, ["album/one.bin", "album/two.bin"]);
    assert_eq!(by_index(&before), [(0, 1), (1, 1)]);
    assert_eq!(by_index(&after), [(0, 1), (1, 0)]);
    assert_eq!(engine_wanted, [true, false]);
    assert_eq!(missing.status, StatusCode::CONFLICT);
    assert_eq!(by_index(&restored), [(0, 1), (1, 1)]);
    rig.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn stop_and_start_follow_the_state() {
    let rig = rig().await;
    let hash = rig.add_album().await;

    rig.post("torrents/stop", &format!("hashes={hash}")).await;
    let stopped = until(&rig.engine, &hash, |t| t.state == State::StoppedUp).await;
    let listed = rig.get("torrents/info?filter=stopped").await.json();
    rig.post("torrents/resume", "hashes=all").await;
    let running = until(&rig.engine, &hash, seeding).await;

    assert_eq!(stopped.state, State::StoppedUp);
    assert_eq!(hashes(&listed), [hash.as_str()]);
    assert_eq!(listed[0]["state"], "stoppedUP");
    assert!(running.state.is_complete());
    rig.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn priority_endpoints_answer_ok_without_queueing() {
    let rig = rig().await;
    let hash = rig.add_album().await;

    for endpoint in ["topPrio", "bottomPrio", "increasePrio", "decreasePrio"] {
        let reply = rig
            .post(&format!("torrents/{endpoint}"), &format!("hashes={hash}"))
            .await;
        assert_eq!(
            (reply.status, reply.body.as_str()),
            (StatusCode::OK, ""),
            "{endpoint}"
        );
    }
    rig.finish().await;
}
