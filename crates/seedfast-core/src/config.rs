//! `config.toml`: which engine to talk to, and the alert settings. The
//! password is never here; see [`crate::secret`].

use std::collections::BTreeMap;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::endpoint::Endpoint;
use crate::paths::Paths;
use crate::secret::{SecretError, Secrets};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// The profile in use; a key of `profiles`.
    pub active: String,
    pub profiles: BTreeMap<String, Endpoint>,
    pub notifications: Notifications,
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
    #[error("No qBittorrent connection is set up yet.")]
    NoProfile,
    #[error(transparent)]
    Secret(#[from] SecretError),
}

impl ConfigError {
    fn io(path: &Path, err: &std::io::Error) -> Self {
        Self::Io {
            path: path.display().to_string(),
            detail: err.to_string(),
        }
    }
}

impl Config {
    /// A missing file is the first run: an empty config.
    ///
    /// # Errors
    /// The file exists but cannot be read or parsed.
    pub fn load(paths: &Paths) -> Result<Self, ConfigError> {
        let path = paths.config_file();
        match std::fs::read_to_string(&path) {
            Ok(text) => toml::from_str(&text).map_err(|err| ConfigError::Parse(err.to_string())),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(err) => Err(ConfigError::io(&path, &err)),
        }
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

    /// The active profile's engine.
    #[must_use]
    pub fn endpoint(&self) -> Option<Endpoint> {
        self.profiles.get(&self.active).cloned()
    }
}

/// Saves `endpoint` as profile `name`, makes it active and keeps the
/// password in the keyring (or forgets it, for an engine without one).
///
/// # Errors
/// The config cannot be written or the keyring refuses.
pub fn remember(
    paths: &Paths,
    config: &mut Config,
    secrets: &dyn Secrets,
    name: &str,
    endpoint: Endpoint,
    password: Option<&str>,
) -> Result<(), ConfigError> {
    match password {
        Some(password) => secrets.put(name, endpoint.base(), password)?,
        None => secrets.delete(name)?,
    }
    config.profiles.insert(name.to_owned(), endpoint);
    name.clone_into(&mut config.active);
    config.save(paths)
}

/// The engine and password to connect with. `SEEDFAST_URL`, `SEEDFAST_USER`
/// and `SEEDFAST_PASSWORD` win over the active profile and the keyring.
///
/// # Errors
/// [`ConfigError::NoProfile`] with neither a profile nor `SEEDFAST_URL`;
/// the keyring's error when it has to be asked and fails.
pub fn resolve(
    config: &Config,
    secrets: &dyn Secrets,
    env: &dyn Fn(&str) -> Option<String>,
) -> Result<(Endpoint, Option<String>), ConfigError> {
    let profile = config.endpoint();
    let url = env("SEEDFAST_URL")
        .or_else(|| profile.as_ref().map(|p| p.url.clone()))
        .ok_or(ConfigError::NoProfile)?;
    let username = env("SEEDFAST_USER")
        .or_else(|| profile.as_ref().map(|p| p.username.clone()))
        .unwrap_or_else(|| Endpoint::default().username);
    let password = match env("SEEDFAST_PASSWORD") {
        Some(password) => Some(password),
        None if profile.is_some() => secrets.get(&config.active)?,
        None => None,
    };
    Ok((Endpoint { url, username }, password))
}
