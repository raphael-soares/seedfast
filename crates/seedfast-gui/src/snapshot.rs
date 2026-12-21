//! What the window draws from: the engine's state as of the last poll.

use std::path::{Path, PathBuf};

use seedfast_core::engine::{Engine, FileEntry, Peer};
use seedfast_core::model::{self, CategoryNode, ServerState, Torrent};

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Snapshot {
    pub torrents: Vec<Torrent>,
    pub categories: Vec<CategoryNode>,
    pub tags: Vec<String>,
    /// Tracker hosts and how many torrents use each.
    pub trackers: Vec<(String, usize)>,
    pub server: ServerState,
    /// Every category the engine knows and its own folder, if any.
    pub category_folders: Vec<(String, Option<PathBuf>)>,
    /// Where a torrent without a category folder goes.
    pub default_dir: PathBuf,
    /// Bytes left on the disk that holds `default_dir`.
    pub free_space: Option<u64>,
}

impl Snapshot {
    #[must_use]
    pub fn of<'a>(
        torrents: Vec<Torrent>,
        known_categories: impl IntoIterator<Item = &'a str>,
        server: ServerState,
    ) -> Self {
        Self {
            categories: model::categories(known_categories, &torrents),
            tags: model::tags(&torrents),
            trackers: model::trackers(&torrents),
            torrents,
            server,
            category_folders: Vec::new(),
            default_dir: PathBuf::new(),
            free_space: None,
        }
    }

    /// Every torrent is stopped: the window menu offers to resume them.
    #[must_use]
    pub fn all_stopped(&self) -> bool {
        !self.torrents.is_empty() && self.torrents.iter().all(|t| t.state.is_stopped())
    }

    /// Where a torrent added to `category` goes: the folder of the category
    /// or of its nearest ancestor that has one, else `default_dir`.
    #[must_use]
    pub fn folder_for(&self, category: &str) -> &Path {
        let mut path = category;
        while !path.is_empty() {
            let own = self.category_folders.iter().find(|(name, _)| name == path);
            if let Some((_, Some(folder))) = own {
                return folder;
            }
            path = path.rsplit_once('/').map_or("", |(parent, _)| parent);
        }
        &self.default_dir
    }
}

/// What the detail pane shows for one torrent; polled only while it shows.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DetailData {
    pub hash: String,
    pub files: Vec<FileEntry>,
    pub trackers: Vec<String>,
    pub peers: Vec<Peer>,
    /// One entry per piece: whether it is on disk.
    pub pieces: Vec<bool>,
}

impl DetailData {
    #[must_use]
    pub fn of(engine: &Engine, hash: &str) -> Self {
        Self {
            hash: hash.to_owned(),
            files: engine.files(hash),
            trackers: engine.trackers(hash),
            peers: engine.peers(hash),
            pieces: engine.pieces(hash),
        }
    }
}
