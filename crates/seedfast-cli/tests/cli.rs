#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::process::{Command, Output};

use seedfast_testkit::{Answer, FakeQbt, PASSWORD, USERNAME};

const SAMPLE: &str = "dbfd0073529943ee4eb1d0e34f0645cec53be4bb";

fn seedfast(url: &str, password: &str, args: &[&str]) -> Output {
    let home = tempfile::tempdir().unwrap();
    Command::new(env!("CARGO_BIN_EXE_seedfast"))
        .args(args)
        .env_clear()
        .env("HOME", home.path())
        .env("SEEDFAST_KEYSTORE", "memory")
        .env("SEEDFAST_URL", url)
        .env("SEEDFAST_USER", USERNAME)
        .env("SEEDFAST_PASSWORD", password)
        .output()
        .unwrap()
}

fn stdout(output: &Output) -> String {
    String::from_utf8(output.stdout.clone()).unwrap()
}

#[test]
fn list_json_has_name_progress_state() {
    let fake = FakeQbt::start();

    let output = seedfast(&fake.url(), PASSWORD, &["list", "--json"]);

    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let list: serde_json::Value = serde_json::from_str(&stdout(&output)).unwrap();
    let sample = list
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["hash"] == SAMPLE)
        .unwrap();
    assert_eq!(sample["name"], "sample");
    assert_eq!(sample["progress"], 1.0);
    assert_eq!(sample["state"], "stalledUP");
}

#[test]
fn list_text_is_one_line_per_torrent_and_filters() {
    let fake = FakeQbt::start();

    let all = seedfast(&fake.url(), PASSWORD, &["list"]);
    let movies = seedfast(&fake.url(), PASSWORD, &["list", "--filter", "Movies"]);
    let seeding = seedfast(
        &fake.url(),
        PASSWORD,
        &["list", "--filter", "state:seeding"],
    );
    let bad = seedfast(
        &fake.url(),
        PASSWORD,
        &["list", "--filter", "state:sleeping"],
    );

    assert_eq!(stdout(&all).lines().count(), 2, "{}", stdout(&all));
    assert!(
        stdout(&seeding).starts_with("dbfd0073  100.0%  Seeding, idle  sample\n"),
        "{}",
        stdout(&seeding)
    );
    assert_eq!(stdout(&seeding).lines().count(), 1);
    assert_eq!(stdout(&movies).lines().count(), 1);
    assert!(stdout(&movies).contains("Big Buck Bunny"));
    assert_eq!(bad.status.code(), Some(2));
}

#[test]
fn unreachable_engine_exits_3() {
    let url = {
        let fake = FakeQbt::start();
        fake.url()
    };

    let output = seedfast(&url, PASSWORD, &["list"]);

    assert_eq!(output.status.code(), Some(3), "{output:?}");
}

#[test]
fn unknown_hash_exits_4() {
    let fake = FakeQbt::start();
    fake.route("torrents/stop", Answer::ok(""));

    let output = seedfast(&fake.url(), PASSWORD, &["stop", &"0".repeat(40)]);

    assert_eq!(output.status.code(), Some(4), "{output:?}");
    assert!(fake.requests_to("torrents/stop").is_empty());
}

#[test]
fn short_hashes_from_the_list_are_accepted() {
    let fake = FakeQbt::start();
    fake.route("torrents/stop", Answer::ok(""));

    let output = seedfast(&fake.url(), PASSWORD, &["stop", "dbfd0073"]);

    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let request = fake.requests_to("torrents/stop").pop().unwrap();
    assert_eq!(request.param("hashes").as_deref(), Some(SAMPLE));
}

#[test]
fn delete_refuses_all() {
    let fake = FakeQbt::start();

    let output = seedfast(&fake.url(), PASSWORD, &["delete", "all"]);

    assert_eq!(output.status.code(), Some(2), "{output:?}");
    assert!(fake.requests_to("torrents/delete").is_empty());
}

#[test]
fn engine_errors_exit_4() {
    let fake = FakeQbt::start();
    fake.route(
        "torrents/setCategory",
        Answer::new(409, "Incorrect category name"),
    );

    let output = seedfast(&fake.url(), PASSWORD, &["category", "Nope", "dbfd0073"]);

    assert_eq!(output.status.code(), Some(4), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stderr).contains("Incorrect category name"));
}

#[test]
fn env_password_is_used() {
    let fake = FakeQbt::start();

    let good = seedfast(&fake.url(), PASSWORD, &["list"]);
    let wrong = seedfast(&fake.url(), "wrong", &["list"]);

    assert_eq!(good.status.code(), Some(0), "{good:?}");
    assert_eq!(wrong.status.code(), Some(3), "{wrong:?}");
    let logins = fake.requests_to("auth/login");
    assert_eq!(logins[0].param("password").as_deref(), Some(PASSWORD));
    assert_eq!(logins[1].param("password").as_deref(), Some("wrong"));
}

#[test]
fn add_prints_the_hash() {
    let fake = FakeQbt::start();
    let magnet = "magnet:?xt=urn:btih:dd8255ecdc7ca55fb0bbf81323d87062db1f6d1c";

    let output = seedfast(
        &fake.url(),
        PASSWORD,
        &["add", magnet, "--category", "Movies"],
    );

    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert_eq!(
        stdout(&output),
        "dd8255ecdc7ca55fb0bbf81323d87062db1f6d1c\n"
    );
    let request = fake.requests_to("torrents/add").pop().unwrap();
    assert_eq!(request.param("category").as_deref(), Some("Movies"));
}
