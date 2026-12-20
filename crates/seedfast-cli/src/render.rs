use seedfast_core::model::State;
use serde_json::Value;

/// `<hash8>  <progress%>  <state>  <name>`
pub fn line(torrent: &Value) -> String {
    let hash = torrent["hash"].as_str().unwrap_or_default();
    format!(
        "{}  {:>5.1}%  {}  {}",
        hash.get(..8).unwrap_or(hash),
        torrent["progress"].as_f64().unwrap_or_default() * 100.0,
        State::parse(torrent["state"].as_str().unwrap_or_default()).label(),
        torrent["name"].as_str().unwrap_or_default()
    )
}
