#![allow(clippy::unwrap_used, clippy::panic, reason = "test helpers")]

use std::collections::BTreeSet;
use std::net::{SocketAddr, TcpListener};
use std::path::{Path, PathBuf};
use std::time::Duration;

use seedfast_core::config::Config;
use seedfast_core::config::Goals;
use seedfast_core::engine::ticker::Ticker;
use seedfast_core::engine::{AddRequest, AddSource, Engine, EngineError};
use seedfast_core::model::{State, Torrent};
use seedfast_core::paths::Paths;
use seedfast_core::store::{Entry, Pending, Recovery, Store};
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

#[tokio::test(flavor = "multi_thread")]
async fn the_last_activity_comes_back_after_a_restart() {
    let (node, engine, _, hash, _) = seeder().await;
    assert_eq!(until(&engine, &hash, |_| true).await.last_activity, None);
    engine.stop().await.unwrap();
    let moved_at = jiff::Timestamp::from_second(1_700_000_300).unwrap();
    edit_store(&node, |store| {
        store.entries.get_mut(&hash).unwrap().last_activity = Some(moved_at);
    });

    let engine = node.start().await;

    assert_eq!(
        until(&engine, &hash, |_| true).await.last_activity,
        Some(moved_at)
    );
    engine.stop().await.unwrap();
}

const MAGNET_HASH: &str = "0123456789abcdef0123456789abcdef01234567";

fn stored(node: &Node) -> Store {
    Store::load(&node.paths.store_file()).unwrap()
}

fn edit_store(node: &Node, change: impl FnOnce(&mut Store)) {
    let mut store = stored(node);
    change(&mut store);
    store.save(&node.paths.store_file()).unwrap();
}

fn magnet_request() -> AddRequest {
    AddRequest::new(AddSource::Magnet(format!(
        "magnet:?xt=urn:btih:{MAGNET_HASH}&dn=Some%20Show"
    )))
}

#[tokio::test(flavor = "multi_thread")]
async fn crash_before_the_entry_was_written_keeps_the_pending_category() {
    let (node, engine, _, hash, _) = seeder().await;
    engine.stop().await.unwrap();
    let added_on = jiff::Timestamp::from_second(1_600_000_000).unwrap();
    edit_store(&node, |store| {
        store.entries.remove(&hash);
        store.pending.insert(
            hash.clone(),
            Pending {
                magnet: format!("magnet:?xt=urn:btih:{hash}"),
                category: "Radarr".into(),
                tags: BTreeSet::from(["4k".to_owned()]),
                added_on,
                ..Pending::default()
            },
        );
    });

    let engine = node.start().await;
    let back = until(&engine, &hash, seeding).await;
    engine.stop().await.unwrap();

    assert_eq!(back.category, "Radarr");
    assert_eq!(back.tags, ["4k"]);
    assert_eq!(back.added_on, added_on);
    assert!(stored(&node).pending.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn failed_move_leaves_the_torrent_running() {
    let (node, engine, _, hash, root) = seeder().await;
    let blocker = node.paths.home.join("blocker");
    std::fs::write(&blocker, b"a file, not a folder").unwrap();

    let moved = engine.relocate(&hash, blocker.join("inside")).await;

    assert!(matches!(moved, Err(EngineError::Move(_))));
    let after = until(&engine, &hash, |t| {
        seeding(t) && t.state != State::StoppedUp
    })
    .await;
    assert_eq!(after.save_path, root);
    assert!(root.join("album/one.bin").exists());
    assert!(stored(&node).recovering.is_empty());
    engine.stop().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn torrent_taken_out_mid_move_is_added_back_at_start() {
    let (node, engine, bytes, hash, root) = seeder().await;
    engine
        .delete(std::slice::from_ref(&hash), false)
        .await
        .unwrap();
    engine.stop().await.unwrap();
    edit_store(&node, |store| {
        store.recovering.insert(
            hash.clone(),
            Recovery {
                torrent: hex::encode(&bytes),
                output: root.join("album"),
                category: "Movies".into(),
                ..Recovery::default()
            },
        );
    });

    let engine = node.start().await;
    let back = until(&engine, &hash, seeding).await;
    engine.stop().await.unwrap();

    assert_eq!(back.category, "Movies");
    assert_eq!(back.save_path, root);
    assert!(stored(&node).recovering.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn totals_survive_a_kill_without_double_counting() {
    let (seed_node, seed, bytes, hash, _) = seeder().await;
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
    until(&seed, &hash, |t| t.uploaded > 0).await;
    leech.stop().await.unwrap();
    Ticker::default()
        .tick(&seed, jiff::Timestamp::now(), &Goals::default())
        .await
        .unwrap();
    let killed_file = std::fs::read(seed_node.paths.store_file()).unwrap();
    let checkpoint = stored(&seed_node).entries[&hash].uploaded_live;
    assert!(checkpoint > 0);
    seed.stop().await.unwrap();
    std::fs::write(seed_node.paths.store_file(), killed_file).unwrap();

    let seed = seed_node.start().await;
    let first = until(&seed, &hash, seeding).await;
    seed.stop().await.unwrap();
    let seed = seed_node.start().await;
    let second = until(&seed, &hash, seeding).await;
    seed.stop().await.unwrap();

    assert_eq!(first.uploaded, checkpoint);
    assert_eq!(second.uploaded, checkpoint);
}

#[tokio::test(flavor = "multi_thread")]
async fn deleting_a_pending_magnet_removes_its_entry_too() {
    let mut node = node();
    let engine = node.first_start().await;
    engine.add(magnet_request()).await.unwrap();
    engine.stop().await.unwrap();
    edit_store(&node, |store| {
        store.entries.insert(
            MAGNET_HASH.to_owned(),
            Entry {
                uploaded_base: 5_000,
                ..Entry::default()
            },
        );
    });
    let engine = node.start().await;

    engine
        .delete(&[MAGNET_HASH.to_owned()], false)
        .await
        .unwrap();
    engine.stop().await.unwrap();

    let store = stored(&node);
    assert!(store.pending.is_empty());
    assert!(store.entries.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn start_drops_entries_nobody_holds() {
    let mut node = node();
    let engine = node.first_start().await;
    engine.stop().await.unwrap();
    edit_store(&node, |store| {
        store.entries.insert("ab".repeat(20), Entry::default());
    });

    let engine = node.start().await;
    engine.stop().await.unwrap();

    assert!(stored(&node).entries.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn delete_saves_what_it_removed_before_failing_on_a_later_hash() {
    let mut node = node();
    let engine = node.first_start().await;
    engine.add(magnet_request()).await.unwrap();

    let result = engine
        .delete(&[MAGNET_HASH.to_owned(), "ff".repeat(20)], false)
        .await;

    assert!(matches!(result, Err(EngineError::NotFound(_))));
    assert!(stored(&node).pending.is_empty());
    engine.stop().await.unwrap();
}

fn long_ago() -> std::time::SystemTime {
    std::time::UNIX_EPOCH + Duration::from_secs(1_600_000_000)
}

fn age(root: &Path) {
    for name in ["one.bin", "two.bin"] {
        std::fs::File::options()
            .write(true)
            .open(root.join("album").join(name))
            .unwrap()
            .set_modified(long_ago())
            .unwrap();
    }
}

fn modified(root: &Path) -> Vec<std::time::SystemTime> {
    ["one.bin", "two.bin"]
        .iter()
        .map(|name| {
            std::fs::metadata(root.join("album").join(name))
                .unwrap()
                .modified()
                .unwrap()
        })
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn adding_over_complete_files_keeps_their_modification_time() {
    let mut node = node();
    let root = node.paths.home.join("seed");
    let bytes = payload(&root).await;
    age(&root);
    let engine = node.first_start().await;

    let hash = engine.add(request(&bytes, &root)).await.unwrap();
    until(&engine, &hash, seeding).await;

    assert_eq!(modified(&root), [long_ago(), long_ago()]);
    engine.stop().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_restart_keeps_the_modification_time_of_the_files() {
    let (node, engine, _, hash, root) = seeder().await;
    engine.stop().await.unwrap();
    age(&root);

    let engine = node.start().await;
    until(&engine, &hash, seeding).await;

    assert_eq!(modified(&root), [long_ago(), long_ago()]);
    engine.stop().await.unwrap();
}
