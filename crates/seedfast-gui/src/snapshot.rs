//! What the window draws from: the engine's state as of the last poll.

use seedfast_core::model::{self, CategoryNode, ServerState, Torrent};

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Snapshot {
    pub torrents: Vec<Torrent>,
    pub categories: Vec<CategoryNode>,
    pub tags: Vec<String>,
    /// Tracker hosts and how many torrents use each.
    pub trackers: Vec<(String, usize)>,
    pub server: ServerState,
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
        }
    }

    /// Every torrent is stopped: the window menu offers to resume them.
    #[must_use]
    pub fn all_stopped(&self) -> bool {
        !self.torrents.is_empty() && self.torrents.iter().all(|t| t.state.is_stopped())
    }
}
