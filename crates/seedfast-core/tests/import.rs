#![allow(clippy::unwrap_used, clippy::panic, reason = "test helpers")]

use std::collections::BTreeSet;
use std::net::TcpListener;
use std::path::Path;
use std::time::Duration;

use jiff::Timestamp;
use seedfast_core::config::Config;
use seedfast_core::engine::{AddRequest, AddSource, Engine, EngineError};
use seedfast_core::import::{Imported, scan};
use seedfast_core::model::{State, Torrent};
use seedfast_core::paths::Paths;
use seedfast_core::store::Store;
use tempfile::TempDir;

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

impl Node {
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

fn int(value: i64) -> Vec<u8> {
    format!("i{value}e").into_bytes()
}

fn string(value: &str) -> Vec<u8> {
    format!("{}:{value}", value.len()).into_bytes()
}

fn list(items: &[Vec<u8>]) -> Vec<u8> {
    let mut out = vec![b'l'];
    out.extend(items.concat());
    out.push(b'e');
    out
}

/// Keys must come sorted, as bencode wants.
fn dict(entries: &[(&str, Vec<u8>)]) -> Vec<u8> {
    let mut out = vec![b'd'];
    for (key, value) in entries {
        out.extend(string(key));
        out.extend(value);
    }
    out.push(b'e');
    out
}

/// A `BT_backup` folder with one torrent the way qBittorrent keeps it.
fn backup(hash: &str, torrent: Option<&[u8]>, save_path: &Path) -> TempDir {
    let dir = tempfile::tempdir().unwrap();
    let resume = dict(&[
        ("added_time", int(1_600_000_000)),
        ("completed_time", int(1_600_000_900)),
        ("qBt-category", string("Music/Albums")),
        ("qBt-savePath", string(&save_path.to_string_lossy())),
        ("qBt-tags", list(&[string("library")])),
        ("seeding_time", int(7_200)),
        ("total_downloaded", int(5_000)),
        ("total_uploaded", int(9_000)),
    ]);
    std::fs::write(dir.path().join(format!("{hash}.fastresume")), resume).unwrap();
    if let Some(torrent) = torrent {
        std::fs::write(dir.path().join(format!("{hash}.torrent")), torrent).unwrap();
    }
    dir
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

#[tokio::test(flavor = "multi_thread")]
async fn imported_torrent_keeps_its_files_history_and_totals() {
    let mut node = node();
    let content = node.paths.home.join("qbt-downloads");
    let torrent = payload(&content).await;
    let hash = seedfast_core::torrent_file::info_hash_of_file(&torrent).unwrap();
    let dir = backup(&hash, Some(&torrent), &content);
    let engine = node.start().await;

    let report = engine.import(scan(dir.path()).unwrap(), Vec::new()).await;

    assert_eq!(report.added, std::slice::from_ref(&hash));
    assert!(report.skipped_known.is_empty() && report.failed.is_empty());
    let found = until(&engine, &hash, seeding).await;
    assert_eq!(found.category, "Music/Albums");
    assert_eq!(found.tags, ["library"]);
    assert_eq!(found.save_path, content);
    assert_eq!(
        found.added_on,
        Timestamp::from_second(1_600_000_000).unwrap()
    );
    assert_eq!(
        found.completion_on,
        Some(Timestamp::from_second(1_600_000_900).unwrap())
    );
    assert!(found.uploaded >= 9_000);
    assert!(found.downloaded >= 5_000);
    assert!(found.seeding_time >= 7_200);
    assert_eq!(engine.categories(), ["Music/Albums"]);
    engine.stop().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn known_hash_is_skipped() {
    let mut node = node();
    let content = node.paths.home.join("qbt-downloads");
    let torrent = payload(&content).await;
    let hash = seedfast_core::torrent_file::info_hash_of_file(&torrent).unwrap();
    let dir = backup(&hash, Some(&torrent), &content);
    let engine = node.start().await;
    engine
        .add(AddRequest {
            category: "Mine".to_owned(),
            save_path: Some(content.clone()),
            ..AddRequest::new(AddSource::Bytes(torrent))
        })
        .await
        .unwrap();

    let report = engine.import(scan(dir.path()).unwrap(), Vec::new()).await;

    assert_eq!(report.skipped_known, std::slice::from_ref(&hash));
    assert!(report.added.is_empty() && report.failed.is_empty());
    let kept = until(&engine, &hash, |_| true).await;
    assert_eq!(kept.category, "Mine");
    assert_eq!(kept.uploaded, 0);
    engine.stop().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn torrent_without_file_becomes_pending() {
    let mut node = node();
    let hash = "ab".repeat(20);
    let dir = backup(&hash, None, &node.paths.home);
    let engine = node.start().await;

    let report = engine.import(scan(dir.path()).unwrap(), Vec::new()).await;

    assert_eq!(report.added, std::slice::from_ref(&hash));
    let waiting = until(&engine, &hash, |_| true).await;
    assert_eq!(waiting.state, State::MetaDl);
    assert_eq!(waiting.category, "Music/Albums");
    assert_eq!(
        waiting.added_on,
        Timestamp::from_second(1_600_000_000).unwrap()
    );
    engine.stop().await.unwrap();

    let store = Store::load(&node.paths.store_file()).unwrap();
    let entry = &store.entries[&hash];
    assert_eq!(entry.uploaded_base, 9_000);
    assert_eq!(entry.seeding_seconds, 7_200);
    assert_eq!(
        store.pending[&hash].added_on,
        Timestamp::from_second(1_600_000_000).unwrap()
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_bad_item_fails_alone() {
    let mut node = node();
    let engine = node.start().await;
    let good_hash = "cd".repeat(20);
    let bad = Imported {
        hash: "ef".repeat(20),
        name: None,
        source: AddSource::Bytes(b"not a torrent".to_vec()),
        save_path: None,
        category: String::new(),
        tags: BTreeSet::new(),
        added_on: None,
        completed_on: None,
        uploaded: 0,
        downloaded: 0,
        seeding_seconds: 0,
        stopped: false,
    };
    let good = Imported {
        hash: good_hash.clone(),
        source: AddSource::Magnet(format!("magnet:?xt=urn:btih:{good_hash}")),
        stopped: true,
        ..bad.clone()
    };

    let report = engine.import(vec![bad.clone(), good], Vec::new()).await;

    assert_eq!(report.added, [good_hash]);
    assert_eq!(report.failed.len(), 1);
    assert_eq!(report.failed[0].0, bad.hash);
    assert!(!report.failed[0].1.is_empty());
    engine.stop().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn import_adds_missing_categories_and_keeps_the_folders_already_set() {
    let mut node = node();
    let engine = node.start().await;
    engine
        .create_category("Movies", Some("/mine/movies".into()))
        .unwrap();

    let report = engine
        .import(
            Vec::new(),
            vec![
                ("Games".to_owned(), None),
                ("Games/Switch".to_owned(), Some("/qbt/switch".into())),
                ("Movies".to_owned(), Some("/qbt/movies".into())),
                ("bad//name".to_owned(), None),
            ],
        )
        .await;

    assert_eq!(report.categories_added, 2);
    assert_eq!(
        engine.categories_with_folders(),
        [
            ("Games".to_owned(), None),
            ("Games/Switch".to_owned(), Some("/qbt/switch".into())),
            ("Movies".to_owned(), Some("/mine/movies".into())),
        ]
    );
    engine.stop().await.unwrap();

    let store = Store::load(&node.paths.store_file()).unwrap();
    assert!(store.categories.contains_key("Games/Switch"));
}
