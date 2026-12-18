use serde::{Deserialize, Serialize};

use super::{State, Torrent};

/// What the sidebar selects. The state filters follow the WebUI's.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind", content = "value")]
pub enum Filter {
    #[default]
    All,
    Category(String),
    Uncategorized,
    State(StateFilter),
    Tag(String),
    Untagged,
    /// A tracker host.
    Tracker(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StateFilter {
    Downloading,
    Seeding,
    Completed,
    Stopped,
    Active,
    Inactive,
    Errored,
}

impl StateFilter {
    pub const ALL: [Self; 7] = [
        Self::Downloading,
        Self::Seeding,
        Self::Completed,
        Self::Stopped,
        Self::Active,
        Self::Inactive,
        Self::Errored,
    ];

    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Downloading => "Downloading",
            Self::Seeding => "Seeding",
            Self::Completed => "Completed",
            Self::Stopped => "Stopped",
            Self::Active => "Active",
            Self::Inactive => "Inactive",
            Self::Errored => "Errored",
        }
    }

    #[must_use]
    pub fn matches(self, torrent: &Torrent) -> bool {
        let state = torrent.state;
        match self {
            Self::Downloading => state.is_downloading(),
            Self::Seeding => matches!(
                state,
                State::Uploading
                    | State::ForcedUp
                    | State::StalledUp
                    | State::QueuedUp
                    | State::CheckingUp
            ),
            Self::Completed => state.is_complete(),
            Self::Stopped => state.is_stopped(),
            Self::Active => torrent.is_active(),
            Self::Inactive => !torrent.is_active(),
            Self::Errored => state.is_errored(),
        }
    }
}

impl Filter {
    #[must_use]
    pub fn matches(&self, torrent: &Torrent) -> bool {
        match self {
            Self::All => true,
            Self::Category(path) => in_category(&torrent.category, path),
            Self::Uncategorized => torrent.category.is_empty(),
            Self::State(filter) => filter.matches(torrent),
            Self::Tag(tag) => torrent.tags.iter().any(|t| t == tag),
            Self::Untagged => torrent.tags.is_empty(),
            Self::Tracker(host) => torrent.trackers.iter().any(|t| t == host),
        }
    }
}

/// `category` is `path` or one of its subcategories.
pub(crate) fn in_category(category: &str, path: &str) -> bool {
    category
        .strip_prefix(path)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}
