#![allow(clippy::unwrap_used, clippy::panic, reason = "test helpers")]

use std::net::{SocketAddr, TcpListener};
use std::path::{Path, PathBuf};
use std::time::Duration;

use seedfast_core::config::{Adding, Config};
use seedfast_core::engine::{AddRequest, AddSource, Engine, EngineError};
use seedfast_core::model::{State, Torrent};
use seedfast_core::paths::Paths;
use seedfast_core::torrent_file::info_hash_of_file;
use tempfile::TempDir;

const TRACKER: &str = "udp://127.0.0.1:9/announce";

struct Node {
    _dir: TempDir,
    paths: Paths,
    config: Config,
}

fn free_port() -> u16 {
    TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

fn node() -> Node {
    let dir = tempfile::tempdir().unwrap();
    let paths = Paths::under(dir.path());
    let mut config = Config::default();
    config.engine.listen_port = free_port();
    config.engine.dht = false;
    config.engine.upnp = false;
    config.engine.lsd = false;
    Node {
        _dir: dir,
        paths,
        config,
    }
}

/// A node that skips `*.scr`.
fn skipping() -> Node {
    let mut node = node();
    node.config.adding.skip_patterns = vec!["*.scr".to_owned()];
    node
}

/// A node with one cached tracker and a list URL nothing answers on.
fn with_cached_tracker() -> Node {
    let mut node = node();
    let cache = node.paths.tracker_list_file();
    std::fs::create_dir_all(cache.parent().unwrap()).unwrap();
    std::fs::write(cache, format!("{TRACKER}\n")).unwrap();
    node.config.adding.tracker_list_url = format!("http://127.0.0.1:{}/", free_port());
    node
}

impl Node {
    /// Another test may have taken the port meanwhile.
    async fn start(&mut self) -> Engine {
        for _ in 0..20 {
            match Engine::start(&self.paths, &self.config).await {
                Err(EngineError::Start(why)) if why.contains("in use") => {
                    self.config.engine.listen_port = free_port();
                }
                started => return started.unwrap(),
            }
        }
        panic!("no free port");
    }

    fn address(&self) -> SocketAddr {
        SocketAddr::from(([127, 0, 0, 1], self.config.engine.listen_port))
    }

    fn root(&self) -> PathBuf {
        self.paths.home.join("seed")
    }

    fn copies(&self) -> PathBuf {
        self.paths.home.join("copies")
    }
}

/// A torrent named `pack` holding `movie.mkv` and `setup.scr`, with its
/// files under `<root>/pack`.
async fn payload(root: &Path) -> Vec<u8> {
    let folder = root.join("pack");
    std::fs::create_dir_all(&folder).unwrap();
    for (name, seed) in [("movie.mkv", 7u8), ("setup.scr", 13u8)] {
        let bytes: Vec<u8> = (0..300_000u32)
            .map(|i| u8::try_from((i * u32::from(seed)) % 251).unwrap())
            .collect();
        std::fs::write(folder.join(name), bytes).unwrap();
    }
    let spawner = librqbit::spawn_utils::BlockingSpawner::new(1);
    let created = librqbit::create_torrent(
        &folder,
        librqbit::CreateTorrentOptions {
            name: Some("pack"),
            trackers: Vec::new(),
            piece_length: Some(16_384),
        },
        &spawner,
    )
    .await
    .unwrap();
    created.as_bytes().unwrap().to_vec()
}

/// The same torrent marked private, which gives it another hash.
fn private(torrent: &[u8]) -> Vec<u8> {
    let key = b"6:pieces";
    let at = torrent.windows(key.len()).position(|w| w == key).unwrap() + key.len();
    let colon = at + torrent[at..].iter().position(|b| *b == b':').unwrap();
    let length: usize = std::str::from_utf8(&torrent[at..colon])
        .unwrap()
        .parse()
        .unwrap();
    let end = colon + 1 + length;
    [&torrent[..end], b"7:privatei1e", &torrent[end..]].concat()
}

fn request(bytes: &[u8], save: &Path) -> AddRequest {
    AddRequest {
        save_path: Some(save.to_path_buf()),
        ..AddRequest::new(AddSource::Bytes(bytes.to_vec()))
    }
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

async fn eventually(what: &str, done: impl Fn() -> bool) {
    for _ in 0..300 {
        if done() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("timed out: {what}");
}

fn seeding(t: &Torrent) -> bool {
    t.state.is_complete() && t.state != State::CheckingUp
}

/// The names of the files the engine will download, sorted.
fn wanted(engine: &Engine, hash: &str) -> Vec<String> {
    let mut names: Vec<String> = engine
        .files(hash)
        .into_iter()
        .filter(|file| file.wanted)
        .map(|file| file.path.to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

fn torrent_files(dir: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(dir)
        .map(|items| items.map(|item| item.unwrap().path()).collect())
        .unwrap_or_default()
}

#[tokio::test(flavor = "multi_thread")]
async fn matching_files_start_unselected() {
    let mut node = skipping();
    let bytes = payload(&node.root()).await;
    let engine = node.start().await;

    let hash = engine.add(request(&bytes, &node.root())).await.unwrap();

    assert_eq!(wanted(&engine, &hash), ["movie.mkv"]);
    engine.stop().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_selection_the_caller_sent_is_kept() {
    let mut node = skipping();
    let bytes = payload(&node.root()).await;
    let engine = node.start().await;

    let hash = engine
        .add(AddRequest {
            only_files: Some(vec![0, 1]),
            ..request(&bytes, &node.root())
        })
        .await
        .unwrap();

    assert_eq!(wanted(&engine, &hash), ["movie.mkv", "setup.scr"]);
    engine.stop().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn every_file_matching_leaves_nothing_to_download() {
    let mut node = node();
    node.config.adding.skip_patterns = vec!["*".to_owned()];
    let bytes = payload(&node.root()).await;
    let engine = node.start().await;

    let hash = engine.add(request(&bytes, &node.root())).await.unwrap();

    until(&engine, &hash, |_| true).await;
    assert_eq!(engine.files(&hash).len(), 2);
    assert_eq!(wanted(&engine, &hash), [] as [&str; 0]);
    engine.stop().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_move_keeps_the_selection_the_torrent_has() {
    let mut node = skipping();
    let bytes = payload(&node.root()).await;
    let engine = node.start().await;
    let hash = engine
        .add(AddRequest {
            only_files: Some(vec![0, 1]),
            ..request(&bytes, &node.root())
        })
        .await
        .unwrap();
    until(&engine, &hash, seeding).await;

    engine
        .relocate(&hash, node.paths.home.join("moved"))
        .await
        .unwrap();

    until(&engine, &hash, seeding).await;
    assert_eq!(wanted(&engine, &hash), ["movie.mkv", "setup.scr"]);
    engine.stop().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn import_ignores_the_options() {
    let mut node = with_cached_tracker();
    node.config.adding.skip_patterns = vec!["*.scr".to_owned()];
    node.config.adding.torrent_copy_dir = node.copies();
    let bytes = payload(&node.root()).await;
    let engine = node.start().await;

    let hash = engine
        .add(AddRequest {
            as_is: true,
            ..request(&bytes, &node.root())
        })
        .await
        .unwrap();

    assert_eq!(wanted(&engine, &hash), ["movie.mkv", "setup.scr"]);
    assert_eq!(engine.trackers(&hash), [] as [&str; 0]);
    assert_eq!(torrent_files(&node.copies()), [] as [&Path; 0]);
    engine.stop().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_pending_magnet_gets_the_options_when_metadata_arrives() {
    let mut seed_node = node();
    let bytes = payload(&seed_node.root()).await;
    let seed = seed_node.start().await;
    let hash = seed.add(request(&bytes, &seed_node.root())).await.unwrap();
    let magnet = until(&seed, &hash, seeding).await.magnet_uri;
    let mut node = skipping();
    node.config.adding.torrent_copy_dir = node.copies();
    let engine = node.start().await;

    engine
        .add(AddRequest {
            save_path: Some(node.paths.home.join("dl")),
            peers: vec![seed_node.address()],
            ..AddRequest::new(AddSource::Magnet(magnet))
        })
        .await
        .unwrap();

    until(&engine, &hash, |t| t.has_metadata).await;
    assert_eq!(wanted(&engine, &hash), ["movie.mkv"]);
    let copy = node.copies().join("pack.torrent");
    eventually("the copy", || copy.exists()).await;
    engine.stop().await.unwrap();
    seed.stop().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn the_torrent_file_is_copied_once() {
    let mut node = node();
    node.config.adding.torrent_copy_dir = node.copies();
    let bytes = payload(&node.root()).await;
    let engine = node.start().await;

    let hash = engine.add(request(&bytes, &node.root())).await.unwrap();

    let copy = node.copies().join("pack.torrent");
    assert_eq!(
        info_hash_of_file(&std::fs::read(&copy).unwrap()).unwrap(),
        hash
    );

    engine
        .delete(std::slice::from_ref(&hash), false)
        .await
        .unwrap();
    engine.add(request(&bytes, &node.root())).await.unwrap();

    assert_eq!(torrent_files(&node.copies()), [copy]);
    engine.stop().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_failed_copy_does_not_fail_the_add() {
    let mut node = node();
    std::fs::create_dir_all(&node.paths.home).unwrap();
    std::fs::write(node.copies(), b"a file, not a folder").unwrap();
    node.config.adding.torrent_copy_dir = node.copies();
    let bytes = payload(&node.root()).await;
    let engine = node.start().await;

    let hash = engine.add(request(&bytes, &node.root())).await.unwrap();

    until(&engine, &hash, |_| true).await;
    engine.stop().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn public_torrents_get_the_cached_trackers_and_private_ones_do_not() {
    let mut node = with_cached_tracker();
    let public = payload(&node.root()).await;
    let private_root = node.paths.home.join("private");
    let private = private(&payload(&private_root).await);
    let engine = node.start().await;

    let public = engine.add(request(&public, &node.root())).await.unwrap();
    let private = engine.add(request(&private, &private_root)).await.unwrap();

    assert_ne!(public, private);
    assert_eq!(engine.trackers(&public), [TRACKER]);
    assert_eq!(engine.trackers(&private), [] as [&str; 0]);
    assert_eq!(
        std::fs::read_to_string(node.paths.tracker_list_file()).unwrap(),
        format!("{TRACKER}\n"),
        "a fetch that failed keeps the last good list"
    );
    engine.stop().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn changing_the_options_does_not_need_a_restart() {
    let mut node = node();
    let bytes = payload(&node.root()).await;
    let engine = node.start().await;

    engine.set_adding(&Adding {
        skip_patterns: vec!["*.scr".to_owned()],
        ..Adding::default()
    });
    let hash = engine.add(request(&bytes, &node.root())).await.unwrap();

    assert_eq!(wanted(&engine, &hash), ["movie.mkv"]);
    engine.stop().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn extra_trackers_survive_a_move() {
    let mut node = with_cached_tracker();
    let bytes = payload(&node.root()).await;
    let engine = node.start().await;
    let hash = engine.add(request(&bytes, &node.root())).await.unwrap();
    until(&engine, &hash, seeding).await;

    engine
        .relocate(&hash, node.paths.home.join("moved"))
        .await
        .unwrap();

    until(&engine, &hash, seeding).await;
    assert_eq!(engine.trackers(&hash), [TRACKER]);
    engine.stop().await.unwrap();
}
