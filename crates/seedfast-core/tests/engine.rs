#![allow(clippy::unwrap_used, clippy::panic, reason = "test helpers")]

use std::collections::BTreeSet;
use std::net::{SocketAddr, TcpListener};
use std::path::{Path, PathBuf};
use std::time::Duration;

use seedfast_core::config::Config;
use seedfast_core::engine::{AddRequest, AddSource, Engine, EngineError};
use seedfast_core::model::{State, Torrent};
use seedfast_core::paths::Paths;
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
    async fn start(&self) -> Engine {
        Engine::start(&self.paths, &self.config).await.unwrap()
    }

    /// The first start: another test may have taken the port meanwhile.
    async fn first_start(&mut self) -> Engine {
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

fn seeding(t: &Torrent) -> bool {
    t.state.is_complete() && t.state != State::CheckingUp
}

async fn seeder() -> (Node, Engine, Vec<u8>, String, PathBuf) {
    let mut node = node();
    let root = node.paths.home.join("seed");
    let bytes = payload(&root).await;
    let engine = node.first_start().await;
    let hash = engine.add(request(&bytes, &root)).await.unwrap();
    until(&engine, &hash, seeding).await;
    (node, engine, bytes, hash, root)
}

#[tokio::test(flavor = "multi_thread")]
async fn downloads_from_a_local_seeder_and_reports_finished() {
    let (seed_node, seed, bytes, hash, root) = seeder().await;
    let mut leech_node = node();
    let leech = leech_node.first_start().await;
    let target = leech_node.paths.home.join("dl");

    leech
        .add(AddRequest {
            peers: vec![seed_node.address()],
            ..request(&bytes, &target)
        })
        .await
        .unwrap();

    let done = until(&leech, &hash, seeding).await;
    assert!((done.progress - 1.0).abs() < f64::EPSILON);
    assert_eq!(done.save_path, target);
    assert_eq!(done.content_path, target.join("album"));
    assert_eq!(
        std::fs::read(target.join("album/two.bin")).unwrap(),
        std::fs::read(root.join("album/two.bin")).unwrap()
    );
    leech.stop().await.unwrap();
    seed.stop().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn restart_keeps_torrents_categories_and_history() {
    let (node, engine, _, hash, _) = seeder().await;
    engine
        .set_category(std::slice::from_ref(&hash), "Games/Switch")
        .unwrap();
    engine
        .add_tags(
            std::slice::from_ref(&hash),
            &BTreeSet::from(["library".to_owned()]),
        )
        .unwrap();
    let before = until(&engine, &hash, seeding).await;
    engine.stop().await.unwrap();

    let engine = node.start().await;
    let after = until(&engine, &hash, seeding).await;

    assert_eq!(after.category, "Games/Switch");
    assert_eq!(after.tags, ["library"]);
    assert_eq!(after.added_on, before.added_on);
    engine.stop().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn torrent_without_store_entry_comes_back_uncategorised() {
    let (node, engine, _, hash, _) = seeder().await;
    engine
        .set_category(std::slice::from_ref(&hash), "Movies")
        .unwrap();
    engine.stop().await.unwrap();
    std::fs::remove_file(node.paths.store_file()).unwrap();
    let restarted_at = jiff::Timestamp::now();

    let engine = node.start().await;
    let back = until(&engine, &hash, |_| true).await;

    assert_eq!(back.category, "");
    assert!(back.added_on >= restarted_at);
    engine.stop().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn pending_magnet_survives_restart_as_meta_dl() {
    let mut node = node();
    let engine = node.first_start().await;
    let hash = "0123456789abcdef0123456789abcdef01234567";
    let magnet = format!("magnet:?xt=urn:btih:{hash}&dn=Some%20Show");
    engine
        .add(AddRequest {
            category: "Shows".into(),
            ..AddRequest::new(AddSource::Magnet(magnet))
        })
        .await
        .unwrap();
    engine.stop().await.unwrap();

    let engine = node.start().await;
    let back = until(&engine, hash, |_| true).await;

    assert_eq!(back.state, State::MetaDl);
    assert_eq!(back.name, "Some Show");
    assert_eq!(back.category, "Shows");
    assert!(!back.has_metadata);
    engine.stop().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn delete_with_missing_files_warns_and_removes() {
    let (_node, engine, _, hash, root) = seeder().await;
    std::fs::remove_file(root.join("album/one.bin")).unwrap();

    let warning = engine
        .delete(std::slice::from_ref(&hash), true)
        .await
        .unwrap();

    assert!(warning.is_some_and(|w| w.contains("already gone")));
    assert!(engine.snapshot().torrents.is_empty());
    assert!(!root.join("album/two.bin").exists());
    engine.stop().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn relocate_moves_files_and_keeps_uploaded_total() {
    let (seed_node, seed, bytes, hash, root) = seeder().await;
    let mut leech_node = node();
    let leech = leech_node.first_start().await;
    leech
        .add(AddRequest {
            peers: vec![seed_node.address()],
            ..request(&bytes, &leech_node.paths.home.join("dl"))
        })
        .await
        .unwrap();
    until(&leech, &hash, seeding).await;
    let uploaded = until(&seed, &hash, |t| t.uploaded > 0).await.uploaded;
    leech.stop().await.unwrap();
    let moved = seed_node.paths.home.join("moved");

    seed.relocate(&hash, moved.clone()).await.unwrap();

    let after = until(&seed, &hash, seeding).await;
    assert_eq!(after.save_path, moved);
    assert!(moved.join("album/one.bin").exists());
    assert!(!root.join("album").exists());
    assert!(after.uploaded >= uploaded);
    seed.stop().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn adding_a_known_hash_is_refused_before_touching_the_session() {
    let (_node, engine, bytes, hash, root) = seeder().await;
    engine
        .set_category(std::slice::from_ref(&hash), "Books")
        .unwrap();

    let again = engine.add(request(&bytes, &root.join("elsewhere"))).await;
    let magnet = engine
        .add(AddRequest::new(AddSource::Magnet(format!(
            "magnet:?xt=urn:btih:{hash}"
        ))))
        .await;

    assert!(matches!(again, Err(EngineError::Exists(h)) if h == hash));
    assert!(matches!(magnet, Err(EngineError::Exists(_))));
    let list = engine.snapshot().torrents;
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].category, "Books");
    assert_eq!(list[0].save_path, root);
    engine.stop().await.unwrap();
}
