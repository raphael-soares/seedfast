use std::cmp::Ordering;
use std::path::Path;

use axum::extract::State;
use axum::http::StatusCode;
use axum::response::Response;
use seedfast_core::model::{State as Phase, StateFilter, Torrent};
use serde_json::{Map, Value, json};

use super::{Params, json, text};
use crate::AppState;

/// qBittorrent's ETA for "never" (100 days).
const NO_ETA: u64 = 8_640_000;

fn slashed(path: &Path) -> String {
    path.components()
        .map(|part| part.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/")
}

#[expect(
    clippy::cast_precision_loss,
    reason = "a progress needs no exact bytes"
)]
fn fraction(part: u64, whole: u64) -> f64 {
    if whole == 0 {
        0.0
    } else {
        part as f64 / whole as f64
    }
}

fn seconds(time: jiff::Timestamp) -> i64 {
    time.as_second()
}

fn torrent_json(torrent: &Torrent) -> Value {
    json!({
        "hash": torrent.hash,
        "infohash_v1": torrent.hash,
        "infohash_v2": "",
        "name": torrent.name,
        "size": torrent.size,
        "progress": torrent.progress,
        "state": torrent.state.as_str(),
        "dlspeed": torrent.dlspeed,
        "upspeed": torrent.upspeed,
        "eta": torrent.eta.unwrap_or(NO_ETA),
        "ratio": torrent.ratio,
        "num_seeds": torrent.num_seeds,
        "num_leechs": torrent.num_leechs,
        "category": torrent.category,
        "tags": torrent.tags.join(", "),
        "added_on": seconds(torrent.added_on),
        "completion_on": torrent.completion_on.map_or(-1, seconds),
        "last_activity": torrent.last_activity.map_or_else(|| seconds(torrent.added_on), seconds),
        "save_path": torrent.save_path.to_string_lossy(),
        "content_path": torrent.content_path.to_string_lossy(),
        "downloaded": torrent.downloaded,
        "uploaded": torrent.uploaded,
        "completed": torrent.completed,
        "amount_left": torrent.size.saturating_sub(torrent.completed),
        "seeding_time": torrent.seeding_time,
        "magnet_uri": torrent.magnet_uri,
        "has_metadata": torrent.has_metadata,
        "trackers_count": torrent.trackers.len(),
        "ratio_limit": -2,
        "seeding_time_limit": -2,
        "inactive_seeding_time_limit": -2,
        "dl_limit": -1,
        "up_limit": -1,
        "priority": 0,
        "force_start": false,
        "auto_tmm": false,
    })
}

fn by_state(filter: &str, torrent: &Torrent) -> bool {
    let state = torrent.state;
    match filter {
        "downloading" => StateFilter::Downloading.matches(torrent),
        "seeding" => StateFilter::Seeding.matches(torrent),
        "completed" => StateFilter::Completed.matches(torrent),
        "paused" | "stopped" => StateFilter::Stopped.matches(torrent),
        "active" => StateFilter::Active.matches(torrent),
        "inactive" => StateFilter::Inactive.matches(torrent),
        "errored" => StateFilter::Errored.matches(torrent),
        "running" | "resumed" => !state.is_stopped(),
        "stalled" => matches!(state, Phase::StalledUp | Phase::StalledDl),
        "stalled_uploading" => state == Phase::StalledUp,
        "stalled_downloading" => state == Phase::StalledDl,
        "checking" => matches!(
            state,
            Phase::CheckingUp | Phase::CheckingDl | Phase::CheckingResumeData
        ),
        "moving" => state == Phase::Moving,
        _ => true,
    }
}

fn order(a: &Value, b: &Value) -> Ordering {
    if let (Some(x), Some(y)) = (a.as_f64(), b.as_f64()) {
        return x.total_cmp(&y);
    }
    let text = |value: &Value| value.as_str().unwrap_or_default().to_lowercase();
    text(a).cmp(&text(b))
}

pub(crate) async fn list(State(app): State<AppState>, params: Params) -> Response {
    let filter = params.get("filter").unwrap_or("all");
    let wanted: Option<Vec<String>> = params.get("hashes").map(|hashes| {
        hashes
            .split('|')
            .map(|hash| hash.trim().to_lowercase())
            .collect()
    });
    let category = params.get("category");
    let tag = params.get("tag");
    let mut rows: Vec<Map<String, Value>> = app
        .engine()
        .snapshot()
        .torrents
        .iter()
        .filter(|torrent| by_state(filter, torrent))
        .filter(|torrent| category.is_none_or(|category| torrent.category == category))
        .filter(|torrent| {
            tag.is_none_or(|tag| {
                if tag.is_empty() {
                    torrent.tags.is_empty()
                } else {
                    torrent.tags.iter().any(|have| have == tag)
                }
            })
        })
        .filter(|torrent| {
            wanted
                .as_ref()
                .is_none_or(|hashes| hashes.contains(&torrent.hash))
        })
        .filter_map(|torrent| match torrent_json(torrent) {
            Value::Object(row) => Some(row),
            _ => None,
        })
        .collect();
    if let Some(key) = params.get("sort") {
        rows.sort_by(|a, b| match (a.get(key), b.get(key)) {
            (Some(a), Some(b)) => order(a, b),
            _ => Ordering::Equal,
        });
        if params.flag("reverse") {
            rows.reverse();
        }
    }
    let offset = params
        .get("offset")
        .and_then(|offset| offset.parse::<i64>().ok())
        .unwrap_or(0);
    let start = if offset < 0 {
        rows.len()
            .saturating_sub(usize::try_from(offset.unsigned_abs()).unwrap_or(usize::MAX))
    } else {
        usize::try_from(offset)
            .unwrap_or(usize::MAX)
            .min(rows.len())
    };
    let limit = params
        .get("limit")
        .and_then(|limit| limit.parse::<usize>().ok())
        .filter(|limit| *limit > 0)
        .unwrap_or(usize::MAX);
    let page: Vec<Value> = rows
        .into_iter()
        .skip(start)
        .take(limit)
        .map(Value::Object)
        .collect();
    json(&Value::Array(page))
}

fn held(app: &AppState, params: &Params) -> Result<Torrent, Response> {
    let hash = params.get("hash").unwrap_or_default().to_lowercase();
    app.engine()
        .snapshot()
        .torrents
        .into_iter()
        .find(|torrent| torrent.hash == hash)
        .ok_or_else(|| text(StatusCode::NOT_FOUND, "Not Found"))
}

pub(crate) async fn properties(State(app): State<AppState>, params: Params) -> Response {
    let torrent = match held(&app, &params) {
        Ok(torrent) => torrent,
        Err(response) => return response,
    };
    json(&json!({
        "hash": torrent.hash,
        "infohash_v1": torrent.hash,
        "name": torrent.name,
        "save_path": torrent.save_path.to_string_lossy(),
        "seeding_time": torrent.seeding_time,
        "addition_date": seconds(torrent.added_on),
        "completion_date": torrent.completion_on.map_or(-1, seconds),
        "total_size": torrent.size,
        "total_downloaded": torrent.downloaded,
        "total_uploaded": torrent.uploaded,
        "share_ratio": torrent.ratio,
    }))
}

/// File names carry the torrent's folder, as qBittorrent's do.
pub(crate) async fn files(State(app): State<AppState>, params: Params) -> Response {
    let torrent = match held(&app, &params) {
        Ok(torrent) => torrent,
        Err(response) => return response,
    };
    let files = app.engine().files(&torrent.hash);
    let single = files.len() == 1 && torrent.content_path == torrent.save_path.join(&files[0].path);
    let root = (!single)
        .then(|| torrent.content_path.file_name())
        .flatten();
    let rows: Vec<Value> = files
        .iter()
        .map(|file| {
            let name = root.map_or_else(
                || slashed(&file.path),
                |root| slashed(&Path::new(root).join(&file.path)),
            );
            json!({
                "index": file.index,
                "name": name,
                "size": file.size,
                "progress": fraction(file.done, file.size),
                "priority": u8::from(file.wanted),
            })
        })
        .collect();
    json(&Value::Array(rows))
}

pub(crate) async fn transfer(State(app): State<AppState>) -> Response {
    let transfer = app.engine().transfer();
    let status = if transfer.connected {
        "connected"
    } else {
        "disconnected"
    };
    json(&json!({
        "connection_status": status,
        "dl_info_speed": transfer.dl_speed,
        "up_info_speed": transfer.up_speed,
        "dl_info_data": transfer.dl_data,
        "up_info_data": transfer.up_data,
        "dht_nodes": transfer.dht_nodes,
    }))
}

pub(crate) async fn tags(State(app): State<AppState>) -> Response {
    json(&json!(app.engine().snapshot().tags))
}

#[cfg(test)]
mod tests {
    use jiff::Timestamp;

    use super::*;

    fn at(second: i64) -> Timestamp {
        Timestamp::from_second(second).unwrap_or_default()
    }

    #[test]
    fn last_activity_is_the_stamp_or_when_it_was_added() {
        let never = Torrent {
            added_on: at(1_700_000_000),
            ..Torrent::default()
        };
        let moved = Torrent {
            last_activity: Some(at(1_700_000_300)),
            ..never.clone()
        };

        assert_eq!(torrent_json(&never)["last_activity"], 1_700_000_000);
        assert_eq!(torrent_json(&moved)["last_activity"], 1_700_000_300);
    }
}
