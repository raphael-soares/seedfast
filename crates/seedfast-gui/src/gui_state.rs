//! What the window remembers between runs, in `$XDG_STATE_HOME/seedfast/gui.json`.

use std::path::{Path, PathBuf};

use fastframe_shell::window::Geometry;
use seedfast_core::paths::Paths;
use serde::{Deserialize, Serialize};

use crate::theme::{NOCTALIA_FILE, ThemeChoice};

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

/// One column of the torrent list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Column {
    Name,
    Size,
    Progress,
    Status,
    Seeds,
    Peers,
    DownSpeed,
    UpSpeed,
    Eta,
    Ratio,
    Category,
    Tags,
    Added,
    Completed,
    SavePath,
    Downloaded,
    Uploaded,
    SeedingTime,
    Trackers,
}

impl Column {
    pub const ALL: [Self; 19] = [
        Self::Name,
        Self::Size,
        Self::Progress,
        Self::Status,
        Self::Seeds,
        Self::Peers,
        Self::DownSpeed,
        Self::UpSpeed,
        Self::Eta,
        Self::Ratio,
        Self::Category,
        Self::Tags,
        Self::Added,
        Self::Completed,
        Self::SavePath,
        Self::Downloaded,
        Self::Uploaded,
        Self::SeedingTime,
        Self::Trackers,
    ];

    /// The columns a first run shows, in order.
    pub const DEFAULT: [Self; 6] = [
        Self::Name,
        Self::Status,
        Self::Size,
        Self::DownSpeed,
        Self::UpSpeed,
        Self::Ratio,
    ];

    /// What a first run showed up to 0.3.2. A file that still holds it was
    /// never changed by hand, so it follows the default.
    const OLD_DEFAULT: [Self; 8] = [
        Self::Name,
        Self::Status,
        Self::Size,
        Self::DownSpeed,
        Self::UpSpeed,
        Self::Eta,
        Self::Ratio,
        Self::Category,
    ];
}

/// The list's order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sort {
    pub column: Column,
    pub descending: bool,
    /// The rows follow the order they were dragged into, not a column.
    #[serde(default)]
    pub manual: bool,
}

impl Default for Sort {
    fn default() -> Self {
        Self {
            column: Column::Added,
            descending: true,
            manual: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GuiState {
    pub sidebar_width: f32,
    pub window: WindowRecord,
    /// The visible columns, in order.
    pub columns: Vec<Column>,
    pub sort: Sort,
    /// The category the add sheet picked last.
    pub last_category: String,
    /// The order the rows were dragged into, as hashes.
    pub order: Vec<String>,
    /// A file written before this key existed follows the Noctalia palette,
    /// as every install did; without that palette file it reads as System.
    pub theme: ThemeChoice,
}

impl Default for GuiState {
    fn default() -> Self {
        Self {
            sidebar_width: SIDEBAR_DEFAULT_WIDTH,
            window: WindowRecord::default(),
            columns: Column::DEFAULT.to_vec(),
            sort: Sort::default(),
            last_category: String::new(),
            order: Vec::new(),
            theme: ThemeChoice::Named(NOCTALIA_FILE.to_owned()),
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
                if state.columns == Column::OLD_DEFAULT {
                    state.columns = Column::DEFAULT.to_vec();
                }
                if !state.columns.contains(&Column::Name) {
                    state.columns.insert(0, Column::Name);
                }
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
            columns: vec![Column::Ratio, Column::Name],
            sort: Sort {
                column: Column::Size,
                descending: false,
                manual: true,
            },
            last_category: "Books/Mangas".into(),
            order: vec!["bb".into(), "aa".into()],
            theme: ThemeChoice::Dark,
        };
        std::fs::write(&path, saved.to_json().unwrap()).unwrap();

        assert_eq!(GuiState::load(&path), saved);
    }

    #[test]
    fn the_old_default_columns_become_the_new_default() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("gui.json");
        std::fs::write(
            &path,
            r#"{"columns": ["name", "status", "size", "down_speed", "up_speed", "eta", "ratio", "category"]}"#,
        )
        .unwrap();

        assert_eq!(GuiState::load(&path).columns, Column::DEFAULT);
    }

    #[test]
    fn a_file_without_a_theme_follows_noctalia() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("gui.json");
        std::fs::write(&path, r#"{"sidebar_width": 250.0}"#).unwrap();

        assert_eq!(
            GuiState::load(&path).theme,
            ThemeChoice::Named("noctalia.json".to_owned())
        );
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
