#![allow(clippy::unwrap_used, clippy::expect_used)]

use seedfast_core::actions::{self, Priority};
use seedfast_core::add::{AddOptions, Source, add};
use seedfast_core::api::Session;
use seedfast_core::detail;
use seedfast_core::endpoint::Endpoint;
use seedfast_core::torrent_file::info_hash_of_file;
use seedfast_testkit::{Answer, FakeQbt, PASSWORD, USERNAME, fixture_bytes};

const BUNNY: &str = "dd8255ecdc7ca55fb0bbf81323d87062db1f6d1c";
const SAMPLE: &str = "dbfd0073529943ee4eb1d0e34f0645cec53be4bb";

fn connect(fake: &FakeQbt) -> Session {
    let endpoint = Endpoint {
        url: fake.url(),
        username: USERNAME.to_owned(),
    };
    Session::connect(&endpoint, Some(PASSWORD)).unwrap()
}

#[test]
fn torrent_file_hash_matches_the_engine() {
    let maindata: serde_json::Value =
        serde_json::from_str(&seedfast_testkit::fixture("maindata_full")).unwrap();
    let engine_hash = maindata["torrents"]
        .as_object()
        .unwrap()
        .iter()
        .find(|(_, t)| t["name"] == "sample")
        .map(|(hash, _)| hash.clone())
        .unwrap();

    let hash = info_hash_of_file(&fixture_bytes("sample.torrent")).unwrap();

    assert_eq!(hash, engine_hash);
}

#[test]
fn add_magnet_holding_for_files_sends_the_stop_condition() {
    let fake = FakeQbt::start();
    let session = connect(&fake);
    let magnet = format!("magnet:?xt=urn:btih:{BUNNY}&dn=Big+Buck+Bunny");
    let opts = AddOptions {
        category: Some("Movies".into()),
        save_path: None,
        hold_for_files: true,
    };

    let hash = add(&session, &Source::Magnet(magnet.clone()), &opts).unwrap();

    assert_eq!(hash, BUNNY);
    let request = fake.requests_to("torrents/add").pop().unwrap();
    assert_eq!(request.part("urls").unwrap().bytes, magnet.as_bytes());
    assert_eq!(
        request.param("stopCondition").as_deref(),
        Some("MetadataReceived")
    );
    assert_eq!(request.param("category").as_deref(), Some("Movies"));
    assert_eq!(request.param("savepath"), None);
}

#[test]
fn add_without_holding_lets_the_engine_decide() {
    let fake = FakeQbt::start();
    let session = connect(&fake);
    let magnet = format!("magnet:?xt=urn:btih:{BUNNY}");

    add(&session, &Source::Magnet(magnet), &AddOptions::default()).unwrap();

    let request = fake.requests_to("torrents/add").pop().unwrap();
    assert_eq!(request.param("stopCondition"), None);
    assert_eq!(request.param("category"), None);
}

#[test]
fn add_file_uploads_it_as_multipart() {
    let fake = FakeQbt::start();
    fake.route(
        "torrents/add",
        Answer::ok(
            r#"{"added_torrent_ids":[],"failure_count":0,"pending_count":0,"success_count":1}"#,
        ),
    );
    let session = connect(&fake);
    let bytes = fixture_bytes("sample.torrent");
    let source = Source::File {
        name: "sample.torrent".into(),
        bytes: bytes.clone(),
    };
    let opts = AddOptions {
        save_path: Some("/srv/Games/Switch".into()),
        ..AddOptions::default()
    };

    let hash = add(&session, &source, &opts).unwrap();

    assert_eq!(hash, SAMPLE, "falls back to the file's own hash");
    let request = fake.requests_to("torrents/add").pop().unwrap();
    let part = request.part("torrents").unwrap();
    assert_eq!(part.filename.as_deref(), Some("sample.torrent"));
    assert_eq!(part.bytes, bytes);
    assert_eq!(
        request.param("savepath").as_deref(),
        Some("/srv/Games/Switch")
    );
}

#[test]
fn adding_a_duplicate_is_a_conflict() {
    let fake = FakeQbt::start();
    fake.route("torrents/add", Answer::new(409, "Conflict"));
    let session = connect(&fake);
    let magnet = format!("magnet:?xt=urn:btih:{BUNNY}");

    let err = add(&session, &Source::Magnet(magnet), &AddOptions::default()).unwrap_err();

    assert!(err.is_conflict(), "{err:?}");
}

#[test]
fn empty_hash_list_means_all() {
    let fake = FakeQbt::start();
    fake.route("torrents/stop", Answer::ok(""));
    let session = connect(&fake);

    actions::stop(&session, &[]).unwrap();

    let request = fake.requests_to("torrents/stop").pop().unwrap();
    assert_eq!(request.method, "POST");
    assert_eq!(request.param("hashes").as_deref(), Some("all"));
}

#[test]
fn several_hashes_are_joined_with_pipes() {
    let fake = FakeQbt::start();
    fake.route("torrents/delete", Answer::ok(""));
    let session = connect(&fake);

    actions::delete(&session, &[BUNNY.to_owned(), SAMPLE.to_owned()], true).unwrap();

    let request = fake.requests_to("torrents/delete").pop().unwrap();
    assert_eq!(request.param("hashes"), Some(format!("{BUNNY}|{SAMPLE}")));
    assert_eq!(request.param("deleteFiles").as_deref(), Some("true"));
}

#[test]
fn skipping_files_posts_priority_zero() {
    let fake = FakeQbt::start();
    fake.route("torrents/filePrio", Answer::ok(""));
    let session = connect(&fake);

    actions::set_file_priority(&session, SAMPLE, &[1, 3], Priority::Skip).unwrap();

    let request = fake.requests_to("torrents/filePrio").pop().unwrap();
    assert_eq!(request.param("hash").as_deref(), Some(SAMPLE));
    assert_eq!(request.param("id").as_deref(), Some("1|3"));
    assert_eq!(request.param("priority").as_deref(), Some("0"));
}

#[test]
fn tracker_edits_use_the_engine_parameter_names() {
    let fake = FakeQbt::start();
    for path in [
        "torrents/editTracker",
        "torrents/addTrackers",
        "torrents/removeTrackers",
    ] {
        fake.route(path, Answer::ok(""));
    }
    let session = connect(&fake);
    let urls = [
        "http://a/announce".to_owned(),
        "http://b/announce".to_owned(),
    ];

    actions::edit_tracker(&session, SAMPLE, "http://a/announce", "http://c/announce").unwrap();
    actions::add_trackers(&session, SAMPLE, &urls).unwrap();
    actions::remove_trackers(&session, SAMPLE, &urls).unwrap();

    let edit = fake.requests_to("torrents/editTracker").pop().unwrap();
    assert_eq!(edit.param("url").as_deref(), Some("http://a/announce"));
    assert_eq!(edit.param("newUrl").as_deref(), Some("http://c/announce"));
    let added = fake.requests_to("torrents/addTrackers").pop().unwrap();
    assert_eq!(
        added.param("urls").as_deref(),
        Some("http://a/announce\nhttp://b/announce")
    );
    let removed = fake.requests_to("torrents/removeTrackers").pop().unwrap();
    assert_eq!(
        removed.param("urls").as_deref(),
        Some("http://a/announce|http://b/announce")
    );
}

#[test]
fn global_limits_send_zero_for_unlimited() {
    let fake = FakeQbt::start();
    fake.route("transfer/setDownloadLimit", Answer::ok(""));
    fake.route("transfer/setUploadLimit", Answer::ok(""));
    let session = connect(&fake);

    actions::set_global_limits(&session, Some(1_048_576), None).unwrap();

    let down = fake.requests_to("transfer/setDownloadLimit").pop().unwrap();
    assert_eq!(down.param("limit").as_deref(), Some("1048576"));
    let up = fake.requests_to("transfer/setUploadLimit").pop().unwrap();
    assert_eq!(up.param("limit").as_deref(), Some("0"));
}

#[test]
fn detail_reads_the_recorded_answers() {
    let fake = FakeQbt::start();
    let session = connect(&fake);

    let properties = detail::properties(&session, SAMPLE).unwrap();
    let files = detail::files(&session, SAMPLE).unwrap();
    let trackers = detail::trackers(&session, SAMPLE).unwrap();
    let pieces = detail::pieces(&session, SAMPLE).unwrap();
    let log = detail::log(&session, None).unwrap();

    assert_eq!(properties.save_path, "/srv/qbt/data");
    assert_eq!(properties.pieces_num, 19);
    assert_eq!(properties.eta, None);
    let names: Vec<(usize, &str, Priority)> = files
        .iter()
        .map(|f| (f.index, f.name.as_str(), f.priority))
        .collect();
    assert_eq!(
        names,
        [
            (0, "sample/movie.bin", Priority::Normal),
            (1, "sample/sub/movie.srt", Priority::Normal),
        ]
    );
    let urls: Vec<&str> = trackers.iter().map(|t| t.url.as_str()).collect();
    assert_eq!(
        urls,
        ["http://127.0.0.1:1/announce"],
        "DHT, PeX and LSD rows are not trackers"
    );
    assert_eq!(pieces.len(), 19);
    assert!(pieces.iter().all(|p| *p == detail::PieceState::Have));
    assert!(
        log.first()
            .unwrap()
            .message
            .starts_with("qBittorrent v5.2.4 started")
    );
    assert_eq!(
        fake.requests_to("log/main")
            .pop()
            .unwrap()
            .param("last_known_id")
            .as_deref(),
        Some("-1")
    );
}

#[test]
fn peers_merge_incremental_answers() {
    let fake = FakeQbt::start();
    fake.queue(
        "sync/torrentPeers",
        Answer::ok(r#"{"full_update":true,"rid":5,"peers":{"1.2.3.4:6881":{"ip":"1.2.3.4","port":6881,"client":"qBittorrent 5.2.4","progress":0.5,"dl_speed":100,"up_speed":0,"country_code":"br"}}}"#),
    );
    fake.queue(
        "sync/torrentPeers",
        Answer::ok(r#"{"rid":6,"peers":{"1.2.3.4:6881":{"dl_speed":300}},"peers_removed":[]}"#),
    );
    fake.queue(
        "sync/torrentPeers",
        Answer::ok(r#"{"rid":7,"peers_removed":["1.2.3.4:6881"]}"#),
    );
    let session = connect(&fake);
    let mut peers = detail::Peers::new(SAMPLE);

    detail::sync_peers(&session, &mut peers).unwrap();
    detail::sync_peers(&session, &mut peers).unwrap();
    let after_two = peers.list();
    detail::sync_peers(&session, &mut peers).unwrap();

    assert_eq!(after_two.len(), 1);
    assert_eq!(after_two[0].client, "qBittorrent 5.2.4");
    assert_eq!(after_two[0].dl_speed, 300);
    assert!(peers.list().is_empty());
    let rids: Vec<Option<String>> = fake
        .requests_to("sync/torrentPeers")
        .iter()
        .map(|r| r.param("rid"))
        .collect();
    assert_eq!(rids, [Some("0".into()), Some("5".into()), Some("6".into())]);
}

#[test]
fn delete_with_no_hashes_removes_nothing() {
    let fake = FakeQbt::start();
    let session = connect(&fake);

    actions::delete(&session, &[], true).unwrap();

    assert!(fake.requests_to("torrents/delete").is_empty());
}
