use std::path::PathBuf;

use jiff::Timestamp;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum State {
    Error,
    MissingFiles,
    Uploading,
    StoppedUp,
    QueuedUp,
    StalledUp,
    CheckingUp,
    ForcedUp,
    Allocating,
    Downloading,
    MetaDl,
    ForcedMetaDl,
    StoppedDl,
    QueuedDl,
    StalledDl,
    CheckingDl,
    ForcedDl,
    CheckingResumeData,
    Moving,
    #[default]
    Unknown,
}

/// The engine's names for the states.
const NAMES: [(State, &str); 19] = [
    (State::Error, "error"),
    (State::MissingFiles, "missingFiles"),
    (State::Uploading, "uploading"),
    (State::StoppedUp, "stoppedUP"),
    (State::QueuedUp, "queuedUP"),
    (State::StalledUp, "stalledUP"),
    (State::CheckingUp, "checkingUP"),
    (State::ForcedUp, "forcedUP"),
    (State::Allocating, "allocating"),
    (State::Downloading, "downloading"),
    (State::MetaDl, "metaDL"),
    (State::ForcedMetaDl, "forcedMetaDL"),
    (State::StoppedDl, "stoppedDL"),
    (State::QueuedDl, "queuedDL"),
    (State::StalledDl, "stalledDL"),
    (State::CheckingDl, "checkingDL"),
    (State::ForcedDl, "forcedDL"),
    (State::CheckingResumeData, "checkingResumeData"),
    (State::Moving, "moving"),
];

impl State {
    #[must_use]
    pub fn parse(value: &str) -> Self {
        NAMES
            .iter()
            .find(|(_, name)| *name == value)
            .map_or(Self::Unknown, |(state, _)| *state)
    }

    /// The engine's name, as `parse` reads it; `unknown` for [`State::Unknown`].
    #[must_use]
    pub fn as_str(self) -> &'static str {
        NAMES
            .iter()
            .find(|(state, _)| *state == self)
            .map_or("unknown", |(_, name)| name)
    }

    /// Every piece is on disk: the states qBittorrent names `*UP`.
    #[must_use]
    pub fn is_complete(self) -> bool {
        matches!(
            self,
            Self::Uploading
                | Self::StoppedUp
                | Self::QueuedUp
                | Self::StalledUp
                | Self::CheckingUp
                | Self::ForcedUp
        )
    }

    /// The engine is trying to download it right now, so it should progress.
    #[must_use]
    pub fn is_active_download(self) -> bool {
        matches!(
            self,
            Self::Downloading
                | Self::ForcedDl
                | Self::MetaDl
                | Self::ForcedMetaDl
                | Self::StalledDl
        )
    }

    /// The WebUI's "Downloading" filter: every `*DL` state.
    #[must_use]
    pub fn is_downloading(self) -> bool {
        matches!(
            self,
            Self::Downloading
                | Self::MetaDl
                | Self::ForcedMetaDl
                | Self::StoppedDl
                | Self::QueuedDl
                | Self::StalledDl
                | Self::CheckingDl
                | Self::ForcedDl
        )
    }

    #[must_use]
    pub fn is_stopped(self) -> bool {
        matches!(self, Self::StoppedDl | Self::StoppedUp)
    }

    #[must_use]
    pub fn is_errored(self) -> bool {
        matches!(self, Self::Error | Self::MissingFiles | Self::Unknown)
    }

    #[must_use]
    pub fn status(self) -> Status {
        match self {
            Self::Downloading
            | Self::ForcedDl
            | Self::MetaDl
            | Self::ForcedMetaDl
            | Self::Allocating => Status::Downloading,
            Self::Uploading | Self::ForcedUp | Self::StalledUp | Self::QueuedUp => Status::Seeding,
            Self::StalledDl | Self::QueuedDl => Status::Stalled,
            Self::StoppedDl | Self::StoppedUp => Status::Stopped,
            Self::CheckingDl | Self::CheckingUp | Self::CheckingResumeData | Self::Moving => {
                Status::Checking
            }
            Self::Error | Self::MissingFiles | Self::Unknown => Status::Error,
        }
    }

    /// The word the list shows.
    #[must_use]
    pub fn label(self) -> &'static str {
        self.status().label()
    }

    /// What exactly the engine is doing, for a tooltip.
    #[must_use]
    pub fn detail(self) -> &'static str {
        match self {
            Self::Error => "Error",
            Self::MissingFiles => "Missing files",
            Self::Uploading | Self::ForcedUp => "Seeding",
            Self::StoppedUp => "Completed and stopped",
            Self::QueuedUp => "Queued to seed",
            Self::StalledUp => "Seeding with no peers downloading",
            Self::CheckingUp | Self::CheckingDl => "Checking",
            Self::Allocating => "Allocating",
            Self::Downloading | Self::ForcedDl => "Downloading",
            Self::MetaDl | Self::ForcedMetaDl => "Fetching metadata",
            Self::StoppedDl => "Stopped",
            Self::QueuedDl => "Queued",
            Self::StalledDl => "Stalled",
            Self::CheckingResumeData => "Checking resume data",
            Self::Moving => "Moving",
            Self::Unknown => "Unknown",
        }
    }
}

/// The six things a state reads as in the list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Downloading,
    Seeding,
    Stalled,
    Stopped,
    Checking,
    Error,
}

impl Status {
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Downloading => "Downloading",
            Self::Seeding => "Seeding",
            Self::Stalled => "Stalled",
            Self::Stopped => "Stopped",
            Self::Checking => "Checking",
            Self::Error => "Error",
        }
    }
}

/// One torrent as the engine last described it. Field names follow
/// qBittorrent's, which the API serves as they are.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Torrent {
    /// Lowercase hex info-hash (v1).
    pub hash: String,
    pub name: String,
    /// Bytes of the selected files.
    pub size: u64,
    /// 0 to 1, of the selected files.
    pub progress: f64,
    pub state: State,
    /// Bytes per second.
    pub dlspeed: u64,
    pub upspeed: u64,
    /// Seconds left; `None` when unknown or done.
    pub eta: Option<u64>,
    pub ratio: f64,
    /// Connected peers that have everything.
    pub num_seeds: u64,
    /// Other connected peers.
    pub num_leechs: u64,
    pub category: String,
    pub tags: Vec<String>,
    pub added_on: Timestamp,
    pub completion_on: Option<Timestamp>,
    /// When it last sent or received data; `None` is never.
    pub last_activity: Option<Timestamp>,
    pub save_path: PathBuf,
    /// The torrent's folder for a multi-file torrent, its file otherwise.
    pub content_path: PathBuf,
    /// All time, including before a move or an import.
    pub downloaded: u64,
    pub uploaded: u64,
    /// Bytes of the selected files on disk.
    pub completed: u64,
    pub seeding_time: u64,
    pub magnet_uri: String,
    /// The hosts of every tracker the torrent has.
    pub trackers: Vec<String>,
    pub has_metadata: bool,
    /// What the engine said went wrong, for [`State::Error`].
    pub error: Option<String>,
}

impl Torrent {
    /// Download or upload is moving right now (the WebUI's "Active").
    #[must_use]
    pub fn is_active(&self) -> bool {
        match self.state {
            State::StalledDl => self.upspeed > 0,
            State::MetaDl
            | State::ForcedMetaDl
            | State::Downloading
            | State::ForcedDl
            | State::Uploading
            | State::ForcedUp => true,
            _ => false,
        }
    }
}

/// What the session moved since it started, and whether it reaches anyone.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Transfer {
    /// DHT is off, or its table holds at least one node.
    pub connected: bool,
    /// Bytes per second.
    pub dl_speed: u64,
    pub up_speed: u64,
    /// Bytes since the engine started.
    pub dl_data: u64,
    pub up_data: u64,
    pub dht_nodes: u64,
}

/// The whole engine at a glance.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ServerState {
    /// Bytes per second.
    pub dl_info_speed: u64,
    pub up_info_speed: u64,
    /// `None` when unlimited.
    pub dl_rate_limit: Option<u64>,
    pub up_rate_limit: Option<u64>,
    pub use_alt_speed_limits: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn every_state() -> impl Iterator<Item = State> {
        NAMES
            .iter()
            .map(|(state, _)| *state)
            .chain([State::Unknown])
    }

    #[test]
    fn every_state_reads_as_one_of_six_words() {
        const WORDS: [&str; 6] = [
            "Downloading",
            "Seeding",
            "Stalled",
            "Stopped",
            "Checking",
            "Error",
        ];

        for state in every_state() {
            assert!(WORDS.contains(&state.label()), "{state:?}");
        }
    }

    #[test]
    fn the_words_group_the_states() {
        let grouped = [
            (State::StalledUp, "Seeding"),
            (State::QueuedUp, "Seeding"),
            (State::StoppedUp, "Stopped"),
            (State::MetaDl, "Downloading"),
            (State::Allocating, "Downloading"),
            (State::QueuedDl, "Stalled"),
            (State::Moving, "Checking"),
            (State::CheckingResumeData, "Checking"),
            (State::MissingFiles, "Error"),
            (State::Unknown, "Error"),
        ];

        for (state, word) in grouped {
            assert_eq!(state.label(), word, "{state:?}");
        }
    }

    #[test]
    fn the_precise_phrase_has_no_comma() {
        for state in every_state() {
            assert!(!state.detail().contains(','), "{state:?}");
        }
        assert_eq!(
            State::StalledUp.detail(),
            "Seeding with no peers downloading"
        );
    }
}
