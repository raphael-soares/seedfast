use jiff::Timestamp;
use serde_json::{Map, Value};

use crate::json::Fields;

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

    /// The words the list shows.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Error => "Error",
            Self::MissingFiles => "Missing files",
            Self::Uploading | Self::ForcedUp => "Seeding",
            Self::StoppedUp => "Completed",
            Self::QueuedUp => "Queued to seed",
            Self::StalledUp => "Seeding, idle",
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

/// One torrent as the engine last described it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Torrent {
    pub hash: String,
    pub name: String,
    pub size: u64,
    pub progress: f64,
    pub state: State,
    pub dlspeed: u64,
    pub upspeed: u64,
    pub eta: Option<u64>,
    pub ratio: f64,
    pub num_seeds: u64,
    pub num_leechs: u64,
    /// `None` until the engine knows it (it reports -1).
    pub availability: Option<f64>,
    pub category: String,
    pub tags: Vec<String>,
    pub added_on: Option<Timestamp>,
    pub completion_on: Option<Timestamp>,
    pub save_path: String,
    pub downloaded: u64,
    pub completed: u64,
    pub magnet_uri: String,
    /// The tracker the engine announces to now; empty when none works.
    pub tracker: String,
    /// The hosts of every tracker the torrent has.
    pub trackers: Vec<String>,
    pub has_metadata: bool,
}

impl Torrent {
    pub(crate) fn from_map(hash: &str, map: &Map<String, Value>, trackers: Vec<String>) -> Self {
        let f = Fields(map);
        let tags = f
            .text("tags")
            .split(',')
            .map(str::trim)
            .filter(|tag| !tag.is_empty())
            .map(ToOwned::to_owned)
            .collect();
        Self {
            hash: hash.to_owned(),
            name: f.text("name"),
            size: f.count("size"),
            progress: f.real("progress"),
            state: State::parse(&f.text("state")),
            dlspeed: f.count("dlspeed"),
            upspeed: f.count("upspeed"),
            eta: f.eta("eta"),
            ratio: f.real("ratio"),
            num_seeds: f.count("num_seeds"),
            num_leechs: f.count("num_leechs"),
            availability: f.known_real("availability"),
            category: f.text("category"),
            tags,
            added_on: f.time("added_on"),
            completion_on: f.time("completion_on"),
            save_path: f.text("save_path"),
            downloaded: f.count("downloaded"),
            completed: f.count("completed"),
            magnet_uri: f.text("magnet_uri"),
            tracker: f.text("tracker"),
            trackers,
            has_metadata: map
                .get("has_metadata")
                .and_then(Value::as_bool)
                .unwrap_or(true),
        }
    }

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

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ServerState {
    pub dl_info_speed: u64,
    pub up_info_speed: u64,
    /// `None` when unlimited.
    pub dl_rate_limit: Option<u64>,
    pub up_rate_limit: Option<u64>,
    pub use_alt_speed_limits: bool,
    pub connection_status: String,
}

impl ServerState {
    pub(crate) fn from_map(map: &Map<String, Value>) -> Self {
        let f = Fields(map);
        Self {
            dl_info_speed: f.count("dl_info_speed"),
            up_info_speed: f.count("up_info_speed"),
            dl_rate_limit: f.limit("dl_rate_limit"),
            up_rate_limit: f.limit("up_rate_limit"),
            use_alt_speed_limits: f.flag("use_alt_speed_limits"),
            connection_status: f.text("connection_status"),
        }
    }
}
