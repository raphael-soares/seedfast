//! `config.toml`: the engine's settings, speed limits, seeding goals, the
//! Radarr and Sonarr API and the alert settings. The API password is never
//! here; see [`crate::secret`].

use std::net::{IpAddr, Ipv4Addr};
use std::ops::RangeInclusive;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::paths::Paths;

/// The dynamic port range a first run picks its listen port from.
pub const LISTEN_PORTS: RangeInclusive<u16> = 49152..=65535;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub engine: EngineConfig,
    pub limits: Limits,
    pub goals: Goals,
    pub api: ApiConfig,
    pub notifications: Notifications,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct EngineConfig {
    /// Empty means the user's download folder.
    pub download_dir: PathBuf,
    /// 0 until the first load picks one.
    pub listen_port: u16,
    pub dht: bool,
    pub upnp: bool,
}

impl Default for EngineConfig {
    fn default() -> Self {
        Self {
            download_dir: PathBuf::new(),
            listen_port: 0,
            dht: true,
            upnp: true,
        }
    }
}

/// Bytes per second; `None` is unlimited.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Limits {
    pub down: Option<u64>,
    pub up: Option<u64>,
    pub alt_down: Option<u64>,
    pub alt_up: Option<u64>,
    pub alt_on: bool,
}

impl Limits {
    /// The limits in force: the alternative ones while they are on.
    #[must_use]
    pub fn current(&self) -> (Option<u64>, Option<u64>) {
        if self.alt_on {
            (self.alt_down, self.alt_up)
        } else {
            (self.down, self.up)
        }
    }
}

/// Reaching either stops a finished torrent. Both off by default.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Goals {
    pub ratio: Option<f64>,
    pub seeding_minutes: Option<u32>,
}

/// The qBittorrent-compatible API for Radarr and Sonarr.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ApiConfig {
    pub enabled: bool,
    pub bind: IpAddr,
    pub port: u16,
    pub username: String,
}

impl Default for ApiConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            bind: IpAddr::V4(Ipv4Addr::LOCALHOST),
            port: 8080,
            username: "admin".to_owned(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Notifications {
    /// A download with no progress for this long raises an alert.
    pub stall_minutes: u32,
}

impl Default for Notifications {
    fn default() -> Self {
        Self { stall_minutes: 30 }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("Can't read or write {path}: {detail}")]
    Io { path: String, detail: String },
    #[error("The config file is not valid: {0}")]
    Parse(String),
}

impl ConfigError {
    fn io(path: &Path, err: &std::io::Error) -> Self {
        Self::Io {
            path: path.display().to_string(),
            detail: err.to_string(),
        }
    }
}

fn random_port() -> u16 {
    let span = u32::from(LISTEN_PORTS.end() - LISTEN_PORTS.start()) + 1;
    let roll = getrandom::u32().unwrap_or_else(|_| std::process::id() ^ 0x9e37);
    let offset = u16::try_from(roll % span).unwrap_or_default();
    LISTEN_PORTS.start() + offset
}

impl Config {
    /// A missing file is the first run: the defaults, with a listen port
    /// picked now and saved so it stays the same.
    ///
    /// # Errors
    /// The file exists but cannot be read or parsed, or the first save fails.
    pub fn load(paths: &Paths) -> Result<Self, ConfigError> {
        let path = paths.config_file();
        let mut config = match std::fs::read_to_string(&path) {
            Ok(text) => toml::from_str(&text).map_err(|err| ConfigError::Parse(err.to_string()))?,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Self::default(),
            Err(err) => return Err(ConfigError::io(&path, &err)),
        };
        if config.engine.listen_port == 0 {
            config.engine.listen_port = random_port();
            config.save(paths)?;
        }
        Ok(config)
    }

    /// Writes a temporary file and renames it over the old one, so a crash
    /// never leaves half a config.
    ///
    /// # Errors
    /// The folder or the file cannot be written.
    pub fn save(&self, paths: &Paths) -> Result<(), ConfigError> {
        let path = paths.config_file();
        let dir = paths.config_dir();
        std::fs::create_dir_all(&dir).map_err(|err| ConfigError::io(&dir, &err))?;
        let text = toml::to_string(self).map_err(|err| ConfigError::Parse(err.to_string()))?;
        let temp = path.with_extension("toml.tmp");
        std::fs::write(&temp, text).map_err(|err| ConfigError::io(&temp, &err))?;
        std::fs::rename(&temp, &path).map_err(|err| ConfigError::io(&path, &err))
    }

    /// Where new torrents go when their category names no folder.
    #[must_use]
    pub fn download_dir(&self, paths: &Paths) -> PathBuf {
        if self.engine.download_dir.as_os_str().is_empty() {
            paths.download_dir.clone()
        } else {
            self.engine.download_dir.clone()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_load_picks_a_port_in_the_dynamic_range_and_keeps_it() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::under(dir.path());

        let first = Config::load(&paths).unwrap().engine.listen_port;
        let second = Config::load(&paths).unwrap().engine.listen_port;

        assert!(LISTEN_PORTS.contains(&first));
        assert_eq!(first, second);
    }

    #[test]
    fn defaults_are_spec_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::under(dir.path());

        let config = Config::load(&paths).unwrap();

        assert!(!config.api.enabled);
        assert_eq!(config.api.bind, IpAddr::V4(Ipv4Addr::LOCALHOST));
        assert_eq!(config.api.port, 8080);
        assert!(config.engine.dht && config.engine.upnp);
        assert_eq!(config.goals, Goals::default());
        assert_eq!(config.notifications.stall_minutes, 30);
        assert_eq!(config.download_dir(&paths), paths.download_dir);
    }

    #[test]
    fn unknown_keys_are_ignored_and_a_broken_file_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::under(dir.path());
        std::fs::create_dir_all(paths.config_dir()).unwrap();
        std::fs::write(
            paths.config_file(),
            "active = \"default\"\n[engine]\nlisten_port = 9386\ndht = false\n",
        )
        .unwrap();

        let config = Config::load(&paths).unwrap();
        assert_eq!(config.engine.listen_port, 9386);
        assert!(!config.engine.dht);
        assert!(config.engine.upnp);

        std::fs::write(paths.config_file(), "[engine\n").unwrap();
        assert!(matches!(Config::load(&paths), Err(ConfigError::Parse(_))));
    }

    #[test]
    fn alternative_limits_apply_only_while_on() {
        let mut limits = Limits {
            down: Some(10),
            up: None,
            alt_down: Some(1),
            alt_up: Some(2),
            alt_on: false,
        };
        assert_eq!(limits.current(), (Some(10), None));
        limits.alt_on = true;
        assert_eq!(limits.current(), (Some(1), Some(2)));
    }
}
