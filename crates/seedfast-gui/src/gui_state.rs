//! What the window remembers between runs, in `$XDG_STATE_HOME/seedfast/gui.json`.

use std::path::{Path, PathBuf};

use fastframe_shell::window::Geometry;
use seedfast_core::paths::Paths;
use serde::{Deserialize, Serialize};

pub const SIDEBAR_MIN_WIDTH: f32 = 200.0;
pub const SIDEBAR_MAX_WIDTH: f32 = 320.0;
pub const SIDEBAR_DEFAULT_WIDTH: f32 = 240.0;

/// [`Geometry`] in a form JSON can hold.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WindowRecord {
    pub size: Option<[f32; 2]>,
    pub position: Option<[f32; 2]>,
    pub maximized: bool,
}

impl From<Geometry> for WindowRecord {
    fn from(geometry: Geometry) -> Self {
        Self {
            size: geometry.size,
            position: geometry.position,
            maximized: geometry.maximized,
        }
    }
}

impl From<WindowRecord> for Geometry {
    fn from(record: WindowRecord) -> Self {
        Self {
            size: record.size,
            position: record.position,
            maximized: record.maximized,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GuiState {
    pub sidebar_width: f32,
    pub window: WindowRecord,
}

impl Default for GuiState {
    fn default() -> Self {
        Self {
            sidebar_width: SIDEBAR_DEFAULT_WIDTH,
            window: WindowRecord::default(),
        }
    }
}

#[must_use]
pub fn file(paths: &Paths) -> PathBuf {
    paths.state_dir().join("gui.json")
}

impl GuiState {
    /// A missing or unreadable file gives the defaults: the window then
    /// opens as on a first run instead of refusing to start.
    #[must_use]
    pub fn load(path: &Path) -> Self {
        let text = match std::fs::read_to_string(path) {
            Ok(text) => text,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Self::default(),
            Err(err) => {
                log::warn!("cannot read {}: {err}", path.display());
                return Self::default();
            }
        };
        match serde_json::from_str::<Self>(&text) {
            Ok(mut state) => {
                state.sidebar_width = state
                    .sidebar_width
                    .clamp(SIDEBAR_MIN_WIDTH, SIDEBAR_MAX_WIDTH);
                state
            }
            Err(err) => {
                log::warn!("{} is not valid, using defaults: {err}", path.display());
                Self::default()
            }
        }
    }

    /// The file's contents. The backend writes them.
    ///
    /// # Errors
    /// The state cannot be encoded as JSON.
    pub fn to_json(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string_pretty(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_file_gives_the_defaults() {
        let dir = tempfile::tempdir().unwrap();

        assert_eq!(
            GuiState::load(&dir.path().join("gui.json")),
            GuiState::default()
        );
    }

    #[test]
    fn saved_state_comes_back_as_it_was() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("gui.json");
        let saved = GuiState {
            sidebar_width: 280.0,
            window: WindowRecord {
                size: Some([960.0, 640.0]),
                position: Some([10.0, 20.0]),
                maximized: true,
            },
        };
        std::fs::write(&path, saved.to_json().unwrap()).unwrap();

        assert_eq!(GuiState::load(&path), saved);
    }

    #[test]
    fn corrupt_file_gives_the_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("gui.json");
        std::fs::write(&path, "{ not json").unwrap();

        assert_eq!(GuiState::load(&path), GuiState::default());
    }

    #[test]
    fn sidebar_width_outside_the_allowed_range_is_clamped() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("gui.json");
        std::fs::write(&path, r#"{"sidebar_width": 900.0}"#).unwrap();

        assert!((GuiState::load(&path).sidebar_width - SIDEBAR_MAX_WIDTH).abs() < f32::EPSILON);
    }
}
