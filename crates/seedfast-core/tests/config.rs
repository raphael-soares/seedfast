#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::HashMap;

use seedfast_core::config::{Config, ConfigError, Notifications, remember, resolve};
use seedfast_core::endpoint::Endpoint;
use seedfast_core::paths::Paths;
use seedfast_core::secret::{Memory, Secrets};

fn paths(dir: &tempfile::TempDir) -> Paths {
    Paths::new(
        dir.path().join("home"),
        dir.path().join("config"),
        dir.path().join("state"),
    )
}

fn no_env(_: &str) -> Option<String> {
    None
}

fn nas() -> Endpoint {
    Endpoint {
        url: "http://nas.lan:8080".into(),
        username: "raphael".into(),
    }
}

#[test]
fn missing_config_is_first_run() {
    let dir = tempfile::tempdir().unwrap();

    let config = Config::load(&paths(&dir)).unwrap();

    assert_eq!(config.endpoint(), None);
    assert_eq!(config.notifications, Notifications { stall_minutes: 30 });
    let err = resolve(&config, &Memory::default(), &no_env).unwrap_err();
    assert!(matches!(err, ConfigError::NoProfile), "{err:?}");
}

#[test]
fn config_round_trips() {
    let dir = tempfile::tempdir().unwrap();
    let paths = paths(&dir);
    let mut config = Config::default();
    config.profiles.insert("nas".into(), nas());
    config.active = "nas".into();
    config.notifications.stall_minutes = 45;

    config.save(&paths).unwrap();
    let loaded = Config::load(&paths).unwrap();

    assert_eq!(loaded, config);
    assert_eq!(loaded.endpoint(), Some(nas()));
    let text = std::fs::read_to_string(paths.config_file()).unwrap();
    assert!(text.contains("[profiles.nas]"), "{text}");
}

#[test]
fn a_broken_config_is_an_error_not_a_first_run() {
    let dir = tempfile::tempdir().unwrap();
    let paths = paths(&dir);
    std::fs::create_dir_all(paths.config_file().parent().unwrap()).unwrap();
    std::fs::write(paths.config_file(), "active = [").unwrap();

    let err = Config::load(&paths).unwrap_err();

    assert!(matches!(err, ConfigError::Parse(_)), "{err:?}");
}

#[test]
fn environment_overrides_config_and_keyring() {
    let dir = tempfile::tempdir().unwrap();
    let secrets = Memory::default();
    let mut config = Config::default();
    remember(
        &paths(&dir),
        &mut config,
        &secrets,
        "nas",
        nas(),
        Some("from-keyring"),
    )
    .unwrap();
    let env: HashMap<&str, &str> = [
        ("SEEDFAST_URL", "http://127.0.0.1:9090"),
        ("SEEDFAST_USER", "admin"),
        ("SEEDFAST_PASSWORD", "from-env"),
    ]
    .into();
    let lookup = |key: &str| env.get(key).map(|v| (*v).to_owned());

    let (endpoint, password) = resolve(&config, &secrets, &lookup).unwrap();
    let (stored, stored_password) = resolve(&config, &secrets, &no_env).unwrap();

    assert_eq!(endpoint.url, "http://127.0.0.1:9090");
    assert_eq!(endpoint.username, "admin");
    assert_eq!(password.as_deref(), Some("from-env"));
    assert_eq!(stored, nas());
    assert_eq!(stored_password.as_deref(), Some("from-keyring"));
}

#[test]
fn the_environment_alone_is_enough() {
    let lookup = |key: &str| (key == "SEEDFAST_URL").then(|| "http://127.0.0.1:8080".to_owned());

    let (endpoint, password) = resolve(&Config::default(), &Memory::default(), &lookup).unwrap();

    assert_eq!(endpoint, Endpoint::default());
    assert_eq!(password, None);
}

#[test]
fn password_never_lands_in_the_config_file() {
    let dir = tempfile::tempdir().unwrap();
    let paths = paths(&dir);
    let secrets = Memory::default();
    let mut config = Config::default();

    remember(
        &paths,
        &mut config,
        &secrets,
        "nas",
        nas(),
        Some("hunter2-secret"),
    )
    .unwrap();

    let text = std::fs::read_to_string(paths.config_file()).unwrap();
    assert!(!text.contains("hunter2-secret"), "{text}");
    assert_eq!(
        secrets.get("nas").unwrap().as_deref(),
        Some("hunter2-secret")
    );
    assert_eq!(Config::load(&paths).unwrap().active, "nas");
}

#[test]
fn remembering_without_a_password_forgets_the_old_one() {
    let dir = tempfile::tempdir().unwrap();
    let paths = paths(&dir);
    let secrets = Memory::default();
    let mut config = Config::default();
    remember(&paths, &mut config, &secrets, "nas", nas(), Some("old")).unwrap();

    remember(&paths, &mut config, &secrets, "nas", nas(), None).unwrap();

    assert_eq!(secrets.get("nas").unwrap(), None);
}
