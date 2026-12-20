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
    pub data_home: PathBuf,
    /// `XDG_RUNTIME_DIR`, where the control socket lives; `None` when unset.
    pub runtime_dir: Option<PathBuf>,
    /// `XDG_DOWNLOAD_DIR` when the environment names it, else `~/Downloads`.
    pub download_dir: PathBuf,
}

impl Paths {
    /// Every folder under `root`, for tests.
    #[must_use]
    pub fn under(root: &std::path::Path) -> Self {
        Self {
            home: root.join("home"),
            config_home: root.join("config"),
            state_home: root.join("state"),
            data_home: root.join("data"),
            runtime_dir: Some(root.join("run")),
            download_dir: root.join("downloads"),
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
        let flatpak_id = lookup("FLATPAK_ID").filter(|id| !id.is_empty());
        let sandboxed = flatpak_id.is_some();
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
            data_home: xdg("XDG_DATA_HOME").unwrap_or_else(|| home.join(".local/share")),
            // The sandbox keeps only this folder across the instances of the app.
            runtime_dir: absolute("XDG_RUNTIME_DIR").map(|dir| match &flatpak_id {
                Some(id) => dir.join("app").join(id),
                None => dir,
            }),
            download_dir: absolute("XDG_DOWNLOAD_DIR").unwrap_or_else(|| home.join("Downloads")),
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

    /// The last tracker list a fetch brought.
    #[must_use]
    pub fn tracker_list_file(&self) -> PathBuf {
        self.state_dir().join("trackers.txt")
    }

    /// The engine's persistence and seedfast's store.
    #[must_use]
    pub fn data_dir(&self) -> PathBuf {
        self.data_home.join(APP_DIR)
    }

    /// librqbit's own persistence folder.
    #[must_use]
    pub fn engine_dir(&self) -> PathBuf {
        self.data_dir().join("engine")
    }

    /// Categories, tags, history and pending magnets.
    #[must_use]
    pub fn store_file(&self) -> PathBuf {
        self.data_dir().join("store.json")
    }

    /// Where the running app listens for the CLI; in the state folder when
    /// there is no runtime folder.
    #[must_use]
    pub fn control_socket(&self) -> PathBuf {
        self.runtime_dir
            .as_ref()
            .map_or_else(|| self.state_dir(), |dir| dir.join(APP_DIR))
            .join("control.sock")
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
        assert_eq!(
            paths.store_file(),
            Path::new("/home/ada/.local/share/seedfast/store.json")
        );
        assert_eq!(paths.download_dir, Path::new("/home/ada/Downloads"));
        assert_eq!(
            paths.control_socket(),
            Path::new("/home/ada/.local/state/seedfast/control.sock")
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
    fn inside_flatpak_the_socket_is_in_the_shared_app_folder() {
        let vars = [
            ("FLATPAK_ID", "io.github.raphael_soares.seedfast"),
            ("HOME", "/home/ada"),
            ("XDG_RUNTIME_DIR", "/run/user/1000"),
        ];

        let paths = Paths::from_lookup(lookup(&vars)).unwrap();

        assert_eq!(
            paths.control_socket(),
            Path::new("/run/user/1000/app/io.github.raphael_soares.seedfast/seedfast/control.sock")
        );
    }

    #[test]
    fn missing_home_is_an_error() {
        assert!(Paths::from_lookup(lookup(&[])).is_err());
    }
}
