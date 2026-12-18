//! What the detail pane and the log read about one torrent or the engine.

use std::collections::BTreeMap;

use jiff::Timestamp;
use serde_json::{Map, Value};

use crate::actions::Priority;
use crate::api::{ApiError, Session};
use crate::json::Fields;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Properties {
    pub save_path: String,
    pub total_size: u64,
    pub piece_size: u64,
    pub pieces_num: u64,
    pub pieces_have: u64,
    pub comment: String,
    pub created_by: String,
    pub creation_date: Option<Timestamp>,
    pub addition_date: Option<Timestamp>,
    pub completion_date: Option<Timestamp>,
    pub last_seen: Option<Timestamp>,
    pub eta: Option<u64>,
    pub share_ratio: f64,
    pub total_downloaded: u64,
    pub total_uploaded: u64,
    pub total_wasted: u64,
    /// Seconds.
    pub time_elapsed: u64,
    pub seeding_time: u64,
    pub dl_speed_avg: u64,
    pub up_speed_avg: u64,
    /// `None` when unlimited.
    pub dl_limit: Option<u64>,
    pub up_limit: Option<u64>,
    pub seeds: u64,
    pub seeds_total: u64,
    pub peers: u64,
    pub peers_total: u64,
    pub nb_connections: u64,
    pub is_private: bool,
    pub infohash_v1: String,
    pub infohash_v2: String,
}

/// # Errors
/// The session's errors, or [`ApiError::Decode`].
pub fn properties(session: &Session, hash: &str) -> Result<Properties, ApiError> {
    let map: Map<String, Value> = get_json(session, "torrents/properties", &[("hash", hash)])?;
    let f = Fields(&map);
    Ok(Properties {
        save_path: f.text("save_path"),
        total_size: f.count("total_size"),
        piece_size: f.count("piece_size"),
        pieces_num: f.count("pieces_num"),
        pieces_have: f.count("pieces_have"),
        comment: f.text("comment"),
        created_by: f.text("created_by"),
        creation_date: f.time("creation_date"),
        addition_date: f.time("addition_date"),
        completion_date: f.time("completion_date"),
        last_seen: f.time("last_seen"),
        eta: f.eta("eta"),
        share_ratio: f.real("share_ratio"),
        total_downloaded: f.count("total_downloaded"),
        total_uploaded: f.count("total_uploaded"),
        total_wasted: f.count("total_wasted"),
        time_elapsed: f.count("time_elapsed"),
        seeding_time: f.count("seeding_time"),
        dl_speed_avg: f.count("dl_speed_avg"),
        up_speed_avg: f.count("up_speed_avg"),
        dl_limit: f.limit("dl_limit"),
        up_limit: f.limit("up_limit"),
        seeds: f.count("seeds"),
        seeds_total: f.count("seeds_total"),
        peers: f.count("peers"),
        peers_total: f.count("peers_total"),
        nb_connections: f.count("nb_connections"),
        is_private: f.flag("is_private"),
        infohash_v1: f.text("infohash_v1"),
        infohash_v2: f.text("infohash_v2"),
    })
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct FileEntry {
    pub index: usize,
    /// The path inside the torrent, `/`-separated.
    pub name: String,
    pub size: u64,
    pub progress: f64,
    pub priority: Priority,
}

/// Empty until a magnet's metadata arrives.
///
/// # Errors
/// The session's errors, or [`ApiError::Decode`].
pub fn files(session: &Session, hash: &str) -> Result<Vec<FileEntry>, ApiError> {
    let list: Vec<Map<String, Value>> = get_json(session, "torrents/files", &[("hash", hash)])?;
    Ok(list
        .iter()
        .enumerate()
        .map(|(position, map)| {
            let f = Fields(map);
            FileEntry {
                index: f
                    .known("index")
                    .and_then(|index| usize::try_from(index).ok())
                    .unwrap_or(position),
                name: f.text("name"),
                size: f.count("size"),
                progress: f.real("progress"),
                priority: Priority::from_engine(f.count("priority")),
            }
        })
        .collect())
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum TrackerStatus {
    Disabled,
    #[default]
    NotContacted,
    Working,
    Updating,
    NotWorking,
    Error,
    Unreachable,
}

impl TrackerStatus {
    fn from_engine(value: u64) -> Self {
        match value {
            0 => Self::Disabled,
            2 => Self::Working,
            3 => Self::Updating,
            4 => Self::NotWorking,
            5 => Self::Error,
            6 => Self::Unreachable,
            _ => Self::NotContacted,
        }
    }

    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Disabled => "Disabled",
            Self::NotContacted => "Not contacted yet",
            Self::Working => "Working",
            Self::Updating => "Updating",
            Self::NotWorking => "Not working",
            Self::Error => "Tracker error",
            Self::Unreachable => "Unreachable",
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TrackerEntry {
    pub url: String,
    pub tier: u64,
    pub status: TrackerStatus,
    /// The tracker's last message, or the first one from its endpoints.
    pub message: String,
    /// `None` until the tracker answers.
    pub seeds: Option<u64>,
    pub leeches: Option<u64>,
    pub peers: Option<u64>,
    pub downloaded: Option<u64>,
}

/// The real trackers; the DHT, PeX and LSD rows the engine adds are left out.
///
/// # Errors
/// The session's errors, or [`ApiError::Decode`].
pub fn trackers(session: &Session, hash: &str) -> Result<Vec<TrackerEntry>, ApiError> {
    let list: Vec<Map<String, Value>> = get_json(session, "torrents/trackers", &[("hash", hash)])?;
    Ok(list
        .iter()
        .map(|map| (Fields(map), map))
        .filter(|(f, _)| !f.text("url").starts_with("** ["))
        .map(|(f, map)| {
            let endpoint_message = map
                .get("endpoints")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(Value::as_object)
                .map(|endpoint| Fields(endpoint).text("msg"))
                .find(|msg| !msg.is_empty())
                .unwrap_or_default();
            let message = Some(f.text("msg"))
                .filter(|msg| !msg.is_empty())
                .unwrap_or(endpoint_message);
            TrackerEntry {
                url: f.text("url"),
                tier: f.count("tier"),
                status: TrackerStatus::from_engine(f.count("status")),
                message,
                seeds: f.known("num_seeds"),
                leeches: f.known("num_leeches"),
                peers: f.known("num_peers"),
                downloaded: f.known("num_downloaded"),
            }
        })
        .collect())
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Peer {
    /// `ip:port`, the engine's key for it.
    pub key: String,
    pub ip: String,
    pub port: u64,
    pub client: String,
    pub country_code: String,
    pub connection: String,
    pub flags: String,
    pub progress: f64,
    pub dl_speed: u64,
    pub up_speed: u64,
    pub downloaded: u64,
    pub uploaded: u64,
    pub relevance: f64,
}

/// The peers of one torrent, kept current with `sync/torrentPeers` the way
/// [`crate::model::Model`] is with `sync/maindata`.
#[derive(Debug, Clone, Default)]
pub struct Peers {
    hash: String,
    rid: u64,
    table: BTreeMap<String, Map<String, Value>>,
}

impl Peers {
    #[must_use]
    pub fn new(hash: &str) -> Self {
        Self {
            hash: hash.to_owned(),
            ..Self::default()
        }
    }

    #[must_use]
    pub fn hash(&self) -> &str {
        &self.hash
    }

    pub fn apply(&mut self, update: &Value) {
        if update.get("full_update").and_then(Value::as_bool) == Some(true) {
            self.table.clear();
        }
        if let Some(rid) = update.get("rid").and_then(Value::as_u64) {
            self.rid = rid;
        }
        if let Some(Value::Object(peers)) = update.get("peers") {
            for (key, fields) in peers {
                if let Value::Object(fields) = fields {
                    let entry = self.table.entry(key.clone()).or_default();
                    for (field, value) in fields {
                        entry.insert(field.clone(), value.clone());
                    }
                }
            }
        }
        for key in update
            .get("peers_removed")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
        {
            self.table.remove(key);
        }
    }

    #[must_use]
    pub fn list(&self) -> Vec<Peer> {
        self.table
            .iter()
            .map(|(key, map)| {
                let f = Fields(map);
                Peer {
                    key: key.clone(),
                    ip: f.text("ip"),
                    port: f.count("port"),
                    client: f.text("client"),
                    country_code: f.text("country_code"),
                    connection: f.text("connection"),
                    flags: f.text("flags"),
                    progress: f.real("progress"),
                    dl_speed: f.count("dl_speed"),
                    up_speed: f.count("up_speed"),
                    downloaded: f.count("downloaded"),
                    uploaded: f.count("uploaded"),
                    relevance: f.real("relevance"),
                }
            })
            .collect()
    }
}

/// # Errors
/// The session's errors, or [`ApiError::Decode`].
pub fn sync_peers(session: &Session, peers: &mut Peers) -> Result<(), ApiError> {
    let rid = peers.rid.to_string();
    let update: Value = get_json(
        session,
        "sync/torrentPeers",
        &[("hash", &peers.hash), ("rid", &rid)],
    )?;
    peers.apply(&update);
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PieceState {
    Missing,
    Downloading,
    Have,
}

/// # Errors
/// The session's errors, or [`ApiError::Decode`].
pub fn pieces(session: &Session, hash: &str) -> Result<Vec<PieceState>, ApiError> {
    let list: Vec<u8> = get_json(session, "torrents/pieceStates", &[("hash", hash)])?;
    Ok(list
        .into_iter()
        .map(|state| match state {
            1 => PieceState::Downloading,
            2 => PieceState::Have,
            _ => PieceState::Missing,
        })
        .collect())
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum LogKind {
    #[default]
    Normal,
    Info,
    Warning,
    Critical,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LogLine {
    pub id: u64,
    pub time: Option<Timestamp>,
    pub kind: LogKind,
    pub message: String,
}

/// The engine's log lines after `after_id`, or all it keeps.
///
/// # Errors
/// The session's errors, or [`ApiError::Decode`].
pub fn log(session: &Session, after_id: Option<u64>) -> Result<Vec<LogLine>, ApiError> {
    let last_known = after_id.map_or_else(|| "-1".to_owned(), |id| id.to_string());
    let list: Vec<Map<String, Value>> =
        get_json(session, "log/main", &[("last_known_id", &last_known)])?;
    Ok(list
        .iter()
        .map(|map| {
            let f = Fields(map);
            LogLine {
                id: f.count("id"),
                time: f.time("timestamp"),
                kind: match f.count("type") {
                    2 => LogKind::Info,
                    4 => LogKind::Warning,
                    8 => LogKind::Critical,
                    _ => LogKind::Normal,
                },
                message: f.text("message"),
            }
        })
        .collect())
}

fn get_json<T: serde::de::DeserializeOwned>(
    session: &Session,
    call: &str,
    query: &[(&str, &str)],
) -> Result<T, ApiError> {
    let body = session.get(&format!("/api/v2/{call}"), query)?;
    serde_json::from_str(&body).map_err(|err| ApiError::Decode(err.to_string()))
}
