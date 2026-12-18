//! One function per engine call that changes something. `hashes` names the
//! torrents; an empty slice means every torrent, except for [`delete`].

use crate::api::{ApiError, Session};

/// A file's download priority, with the engine's numbers.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum Priority {
    Skip = 0,
    #[default]
    Normal = 1,
    High = 6,
    Maximum = 7,
}

impl Priority {
    /// The engine also uses 2 to 5 for "normal" in older resume data.
    #[must_use]
    pub fn from_engine(value: u64) -> Self {
        match value {
            0 => Self::Skip,
            6 => Self::High,
            7 => Self::Maximum,
            _ => Self::Normal,
        }
    }

    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Skip => "Skip",
            Self::Normal => "Normal",
            Self::High => "High",
            Self::Maximum => "Maximum",
        }
    }
}

fn targets(hashes: &[String]) -> String {
    if hashes.is_empty() {
        "all".to_owned()
    } else {
        hashes.join("|")
    }
}

fn post(session: &Session, call: &str, form: &[(&str, &str)]) -> Result<(), ApiError> {
    session
        .post_form(&format!("/api/v2/{call}"), form)
        .map(drop)
}

fn on_hashes(session: &Session, call: &str, hashes: &[String]) -> Result<(), ApiError> {
    post(session, call, &[("hashes", &targets(hashes))])
}

/// # Errors
/// The session's errors.
pub fn start(session: &Session, hashes: &[String]) -> Result<(), ApiError> {
    on_hashes(session, "torrents/start", hashes)
}

/// # Errors
/// The session's errors.
pub fn stop(session: &Session, hashes: &[String]) -> Result<(), ApiError> {
    on_hashes(session, "torrents/stop", hashes)
}

/// Removes the torrents, and their downloaded data with `with_files`. An
/// empty slice removes nothing: there is no "delete everything" here.
///
/// # Errors
/// The session's errors.
pub fn delete(session: &Session, hashes: &[String], with_files: bool) -> Result<(), ApiError> {
    if hashes.is_empty() {
        return Ok(());
    }
    post(
        session,
        "torrents/delete",
        &[
            ("hashes", &targets(hashes)),
            ("deleteFiles", if with_files { "true" } else { "false" }),
        ],
    )
}

/// # Errors
/// The session's errors.
pub fn force_start(session: &Session, hashes: &[String], on: bool) -> Result<(), ApiError> {
    post(
        session,
        "torrents/setForceStart",
        &[
            ("hashes", &targets(hashes)),
            ("value", if on { "true" } else { "false" }),
        ],
    )
}

/// # Errors
/// The session's errors.
pub fn recheck(session: &Session, hashes: &[String]) -> Result<(), ApiError> {
    on_hashes(session, "torrents/recheck", hashes)
}

/// # Errors
/// The session's errors.
pub fn reannounce(session: &Session, hashes: &[String]) -> Result<(), ApiError> {
    on_hashes(session, "torrents/reannounce", hashes)
}

/// An empty `category` removes the category.
///
/// # Errors
/// The session's errors.
pub fn set_category(session: &Session, hashes: &[String], category: &str) -> Result<(), ApiError> {
    post(
        session,
        "torrents/setCategory",
        &[("hashes", &targets(hashes)), ("category", category)],
    )
}

/// # Errors
/// The session's errors.
pub fn add_tags(session: &Session, hashes: &[String], tags: &[String]) -> Result<(), ApiError> {
    post(
        session,
        "torrents/addTags",
        &[("hashes", &targets(hashes)), ("tags", &tags.join(","))],
    )
}

/// # Errors
/// The session's errors.
pub fn remove_tags(session: &Session, hashes: &[String], tags: &[String]) -> Result<(), ApiError> {
    post(
        session,
        "torrents/removeTags",
        &[("hashes", &targets(hashes)), ("tags", &tags.join(","))],
    )
}

/// Moves the data to `location` (turns automatic management off).
///
/// # Errors
/// The session's errors.
pub fn set_location(session: &Session, hashes: &[String], location: &str) -> Result<(), ApiError> {
    post(
        session,
        "torrents/setLocation",
        &[("hashes", &targets(hashes)), ("location", location)],
    )
}

/// `ids` are the file indexes from [`crate::detail::files`].
///
/// # Errors
/// The session's errors.
pub fn set_file_priority(
    session: &Session,
    hash: &str,
    ids: &[usize],
    priority: Priority,
) -> Result<(), ApiError> {
    let ids: Vec<String> = ids.iter().map(ToString::to_string).collect();
    post(
        session,
        "torrents/filePrio",
        &[
            ("hash", hash),
            ("id", &ids.join("|")),
            ("priority", &(priority as u8).to_string()),
        ],
    )
}

/// # Errors
/// The session's errors.
pub fn add_trackers(session: &Session, hash: &str, urls: &[String]) -> Result<(), ApiError> {
    post(
        session,
        "torrents/addTrackers",
        &[("hash", hash), ("urls", &urls.join("\n"))],
    )
}

/// # Errors
/// The session's errors.
pub fn remove_trackers(session: &Session, hash: &str, urls: &[String]) -> Result<(), ApiError> {
    post(
        session,
        "torrents/removeTrackers",
        &[("hash", hash), ("urls", &urls.join("|"))],
    )
}

/// # Errors
/// The session's errors.
pub fn edit_tracker(session: &Session, hash: &str, from: &str, to: &str) -> Result<(), ApiError> {
    post(
        session,
        "torrents/editTracker",
        &[("hash", hash), ("url", from), ("newUrl", to)],
    )
}

/// Switches between the normal and the alternative speed limits.
///
/// # Errors
/// The session's errors.
pub fn toggle_alt_speed(session: &Session) -> Result<(), ApiError> {
    post(session, "transfer/toggleSpeedLimitsMode", &[])
}

/// Bytes per second; `None` is unlimited.
///
/// # Errors
/// The session's errors.
pub fn set_global_limits(
    session: &Session,
    down: Option<u64>,
    up: Option<u64>,
) -> Result<(), ApiError> {
    let limit = |value: Option<u64>| value.unwrap_or(0).to_string();
    post(
        session,
        "transfer/setDownloadLimit",
        &[("limit", &limit(down))],
    )?;
    post(session, "transfer/setUploadLimit", &[("limit", &limit(up))])
}
