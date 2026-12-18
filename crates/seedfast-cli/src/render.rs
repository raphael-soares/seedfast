use seedfast_core::model::Torrent;
use serde_json::{Value, json};

/// `<hash8>  <progress%>  <state>  <name>`
pub fn line(torrent: &Torrent) -> String {
    format!(
        "{}  {:>5.1}%  {}  {}",
        torrent.hash.get(..8).unwrap_or(&torrent.hash),
        torrent.progress * 100.0,
        torrent.state.label(),
        torrent.name
    )
}

pub fn json(torrents: &[Torrent]) -> Value {
    torrents
        .iter()
        .map(|t| {
            json!({
                "hash": t.hash,
                "name": t.name,
                "progress": t.progress,
                "state": t.state.as_str(),
                "size": t.size,
                "downloaded": t.downloaded,
                "dlspeed": t.dlspeed,
                "upspeed": t.upspeed,
                "eta": t.eta,
                "ratio": t.ratio,
                "category": t.category,
                "tags": t.tags,
                "save_path": t.save_path,
                "added_on": t.added_on.map(jiff::Timestamp::as_second),
                "completion_on": t.completion_on.map(jiff::Timestamp::as_second),
            })
        })
        .collect()
}
