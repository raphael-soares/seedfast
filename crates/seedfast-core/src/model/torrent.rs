use jiff::Timestamp;
use serde_json::{Map, Value};

/// qBittorrent's "no estimate" ETA (100 days).
const ETA_INFINITE: u64 = 8_640_000;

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

impl State {
    #[must_use]
    pub fn parse(value: &str) -> Self {
        match value {
            "error" => Self::Error,
            "missingFiles" => Self::MissingFiles,
            "uploading" => Self::Uploading,
            "stoppedUP" => Self::StoppedUp,
            "queuedUP" => Self::QueuedUp,
            "stalledUP" => Self::StalledUp,
            "checkingUP" => Self::CheckingUp,
            "forcedUP" => Self::ForcedUp,
            "allocating" => Self::Allocating,
            "downloading" => Self::Downloading,
            "metaDL" => Self::MetaDl,
            "forcedMetaDL" => Self::ForcedMetaDl,
            "stoppedDL" => Self::StoppedDl,
            "queuedDL" => Self::QueuedDl,
            "stalledDL" => Self::StalledDl,
            "checkingDL" => Self::CheckingDl,
            "forcedDL" => Self::ForcedDl,
            "checkingResumeData" => Self::CheckingResumeData,
            "moving" => Self::Moving,
            _ => Self::Unknown,
        }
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
        let text = |key: &str| {
            map.get(key)
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned()
        };
        let count = |key: &str| map.get(key).and_then(Value::as_u64).unwrap_or_default();
        let real = |key: &str| map.get(key).and_then(Value::as_f64).unwrap_or_default();
        let time = |key: &str| {
            map.get(key)
                .and_then(Value::as_i64)
                .filter(|secs| *secs > 0)
                .and_then(|secs| Timestamp::from_second(secs).ok())
        };
        let tags = text("tags")
            .split(',')
            .map(str::trim)
            .filter(|tag| !tag.is_empty())
            .map(ToOwned::to_owned)
            .collect();
        Self {
            hash: hash.to_owned(),
            name: text("name"),
            size: count("size"),
            progress: real("progress"),
            state: State::parse(&text("state")),
            dlspeed: count("dlspeed"),
            upspeed: count("upspeed"),
            eta: map
                .get("eta")
                .and_then(Value::as_u64)
                .filter(|eta| *eta < ETA_INFINITE),
            ratio: real("ratio"),
            num_seeds: count("num_seeds"),
            num_leechs: count("num_leechs"),
            availability: map
                .get("availability")
                .and_then(Value::as_f64)
                .filter(|a| *a >= 0.0),
            category: text("category"),
            tags,
            added_on: time("added_on"),
            completion_on: time("completion_on"),
            save_path: text("save_path"),
            downloaded: count("downloaded"),
            completed: count("completed"),
            magnet_uri: text("magnet_uri"),
            tracker: text("tracker"),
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
    pub use_alt_speed_limits: bool,
    pub connection_status: String,
}

impl ServerState {
    pub(crate) fn from_map(map: &Map<String, Value>) -> Self {
        Self {
            dl_info_speed: map
                .get("dl_info_speed")
                .and_then(Value::as_u64)
                .unwrap_or_default(),
            up_info_speed: map
                .get("up_info_speed")
                .and_then(Value::as_u64)
                .unwrap_or_default(),
            use_alt_speed_limits: map
                .get("use_alt_speed_limits")
                .and_then(Value::as_bool)
                .unwrap_or_default(),
            connection_status: map
                .get("connection_status")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned(),
        }
    }
}
