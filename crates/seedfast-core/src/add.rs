use serde_json::Value;

use crate::api::{ApiError, Session};
use crate::magnet::info_hash_of_magnet;
use crate::multipart::Multipart;
use crate::torrent_file::info_hash_of_file;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    /// A magnet link (or an http link to a `.torrent`, which the engine fetches).
    Magnet(String),
    File {
        name: String,
        bytes: Vec<u8>,
    },
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AddOptions {
    pub category: Option<String>,
    /// An explicit path turns automatic management off for this torrent.
    pub save_path: Option<String>,
    /// Fetch the metadata, then stop: the file list is ready and nothing
    /// downloads until the add sheet confirms. A plainly stopped magnet never
    /// fetches its metadata.
    pub hold_for_files: bool,
}

/// Adds the torrent and returns its id.
///
/// # Errors
/// [`ApiError::is_conflict`] when the engine added nothing (already in the
/// list, or a link it cannot read); otherwise the session's errors.
pub fn add(session: &Session, source: &Source, opts: &AddOptions) -> Result<String, ApiError> {
    let mut form = Multipart::new();
    let own_hash = match source {
        Source::Magnet(uri) => {
            form = form.text("urls", uri);
            info_hash_of_magnet(uri)
        }
        Source::File { name, bytes } => {
            form = form.file("torrents", name, bytes);
            info_hash_of_file(bytes).ok()
        }
    };
    if let Some(category) = &opts.category {
        form = form.text("category", category);
    }
    if let Some(path) = &opts.save_path {
        form = form.text("savepath", path);
    }
    if opts.hold_for_files {
        form = form.text("stopCondition", "MetadataReceived");
    }
    let (content_type, body) = form.finish();
    let answer = session.post_multipart("/api/v2/torrents/add", &content_type, &body)?;
    let reported = serde_json::from_str::<Value>(&answer)
        .ok()
        .and_then(|answer| {
            answer
                .get("added_torrent_ids")?
                .as_array()?
                .first()?
                .as_str()
                .map(ToOwned::to_owned)
        });
    // The engine leaves the list empty while it downloads an http link.
    reported.or(own_hash).ok_or_else(|| {
        ApiError::Decode("qBittorrent added the torrent but did not say which one.".to_owned())
    })
}
