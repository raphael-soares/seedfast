#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ApiError {
    #[error("Can't reach qBittorrent: {0}")]
    Unreachable(String),
    #[error("qBittorrent rejected the username or password.")]
    Auth,
    #[error(
        "qBittorrent blocked this address after too many failed sign-ins. Wait a while or restart qBittorrent."
    )]
    Banned,
    #[error("qBittorrent {version} is too old. seedfast needs qBittorrent 5.0 or newer.")]
    TooOld { version: String },
    #[error("qBittorrent answered {status}: {body}")]
    Http { status: u16, body: String },
    #[error("qBittorrent sent an answer seedfast can't read: {0}")]
    Decode(String),
}

impl ApiError {
    /// The engine refused because nothing new would be added: the torrent is
    /// already in the list, or the link is not one it can read.
    #[must_use]
    pub fn is_conflict(&self) -> bool {
        matches!(self, Self::Http { status: 409, .. })
    }
}
