//! What the window draws from: the engine's state as of the last poll.

use seedfast_core::model::{CategoryNode, Model, ServerState, Torrent};

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Snapshot {
    pub torrents: Vec<Torrent>,
    pub categories: Vec<CategoryNode>,
    pub tags: Vec<String>,
    /// Tracker hosts and how many torrents use each.
    pub trackers: Vec<(String, usize)>,
    pub server: ServerState,
    /// The engine runs on this machine, so its folders can be opened here.
    pub loopback: bool,
}

impl Snapshot {
    #[must_use]
    pub fn of(model: &Model, loopback: bool) -> Self {
        Self {
            torrents: model.torrents().collect(),
            categories: model.categories(),
            tags: model.tags(),
            trackers: model.trackers(),
            server: model.server(),
            loopback,
        }
    }

    /// Every torrent is stopped: the window menu offers to resume them.
    #[must_use]
    pub fn all_stopped(&self) -> bool {
        !self.torrents.is_empty() && self.torrents.iter().all(|t| t.state.is_stopped())
    }
}
