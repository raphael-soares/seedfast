//! The folders seedfast reads and writes.

use std::ffi::OsString;
use std::path::PathBuf;

const APP_DIR: &str = "seedfast";

#[derive(Debug, thiserror::Error)]
#[error("HOME is not set to an absolute path")]
pub struct HomeNotSet;

/// XDG base directories. Built by hand in tests so nothing depends on
/// process-wide variables.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Paths {
    pub home: PathBuf,
    pub config_home: PathBuf,
    pub state_home: PathBuf,
}

impl Paths {
    #[must_use]
    pub fn new(home: PathBuf, config_home: PathBuf, state_home: PathBuf) -> Self {
        Self {
            home,
            config_home,
            state_home,
        }
    }

    /// Reads `HOME` and the `XDG_*` variables, with the XDG fallbacks for
    /// unset, empty or relative ones. Inside the Flatpak sandbox the host's
    /// values (`HOST_XDG_*`, else the defaults) are used, so the CLI on the
    /// host, the app and the Noctalia theme template share one folder.
    ///
    /// # Errors
    /// `HOME` is unset or relative.
    pub fn from_env() -> Result<Self, HomeNotSet> {
        Self::from_lookup(|key| std::env::var_os(key))
    }

    fn from_lookup(lookup: impl Fn(&str) -> Option<OsString>) -> Result<Self, HomeNotSet> {
        let absolute = |key: &str| {
            lookup(key)
                .map(PathBuf::from)
                .filter(|path| path.is_absolute())
        };
        let sandboxed = lookup("FLATPAK_ID").is_some_and(|id| !id.is_empty());
        let xdg = |key: &str| {
            if sandboxed {
                absolute(&format!("HOST_{key}"))
            } else {
                absolute(key)
            }
        };
        let home = absolute("HOME").ok_or(HomeNotSet)?;
        Ok(Self {
            config_home: xdg("XDG_CONFIG_HOME").unwrap_or_else(|| home.join(".config")),
            state_home: xdg("XDG_STATE_HOME").unwrap_or_else(|| home.join(".local/state")),
            home,
        })
    }

    #[must_use]
    pub fn config_dir(&self) -> PathBuf {
        self.config_home.join(APP_DIR)
    }

    #[must_use]
    pub fn config_file(&self) -> PathBuf {
        self.config_dir().join("config.toml")
    }

    /// Window state and what the alerts already said.
    #[must_use]
    pub fn state_dir(&self) -> PathBuf {
        self.state_home.join(APP_DIR)
    }

    /// Where a theme template (Noctalia) drops color files.
    #[must_use]
    pub fn themes_dir(&self) -> PathBuf {
        self.config_dir().join("themes")
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::path::Path;

    use super::*;

    fn lookup(vars: &[(&str, &str)]) -> impl Fn(&str) -> Option<OsString> {
        let map: HashMap<String, OsString> = vars
            .iter()
            .map(|(k, v)| ((*k).to_owned(), OsString::from(v)))
            .collect();
        move |key| map.get(key).cloned()
    }

    #[test]
    fn xdg_variables_win_over_the_defaults_unless_relative() {
        let vars = [
            ("HOME", "/home/ada"),
            ("XDG_CONFIG_HOME", "/c"),
            ("XDG_STATE_HOME", "relative"),
        ];

        let paths = Paths::from_lookup(lookup(&vars)).unwrap();

        assert_eq!(paths.config_file(), Path::new("/c/seedfast/config.toml"));
        assert_eq!(paths.themes_dir(), Path::new("/c/seedfast/themes"));
        assert_eq!(
            paths.state_dir(),
            Path::new("/home/ada/.local/state/seedfast")
        );
    }

    #[test]
    fn inside_flatpak_the_host_folders_are_used() {
        let vars = [
            ("FLATPAK_ID", "io.github.raphael_soares.seedfast"),
            ("HOME", "/home/ada"),
            ("XDG_CONFIG_HOME", "/home/ada/.var/app/x/config"),
            ("HOST_XDG_STATE_HOME", "/srv/state"),
        ];

        let paths = Paths::from_lookup(lookup(&vars)).unwrap();

        assert_eq!(paths.config_dir(), Path::new("/home/ada/.config/seedfast"));
        assert_eq!(paths.state_dir(), Path::new("/srv/state/seedfast"));
    }

    #[test]
    fn missing_home_is_an_error() {
        assert!(Paths::from_lookup(lookup(&[])).is_err());
    }
}
