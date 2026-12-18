//! A live copy of the engine's state, kept current with
//! `sync/maindata?rid=N`: each answer carries only what changed since `rid`,
//! or everything when `full_update` is set (first call, engine restart).

mod category;
mod filter;
mod torrent;

use std::collections::{BTreeMap, BTreeSet, HashMap};

use serde_json::{Map, Value};

pub use category::CategoryNode;
pub use filter::{Filter, StateFilter};
pub use torrent::{ServerState, State, Torrent};

use crate::api::{ApiError, Session};

#[derive(Debug, Clone, Default)]
pub struct Model {
    rid: u64,
    torrents: BTreeMap<String, Map<String, Value>>,
    categories: BTreeMap<String, Map<String, Value>>,
    tags: BTreeSet<String>,
    /// Tracker URL to the hashes of the torrents that use it.
    trackers: BTreeMap<String, Vec<String>>,
    server: Map<String, Value>,
}

impl Model {
    pub fn apply(&mut self, maindata: &Value) {
        if maindata.get("full_update").and_then(Value::as_bool) == Some(true) {
            *self = Self::default();
        }
        if let Some(rid) = maindata.get("rid").and_then(Value::as_u64) {
            self.rid = rid;
        }
        merge_each(&mut self.torrents, maindata.get("torrents"));
        merge_each(&mut self.categories, maindata.get("categories"));
        for hash in strings(maindata.get("torrents_removed")) {
            self.torrents.remove(hash);
        }
        for name in strings(maindata.get("categories_removed")) {
            self.categories.remove(name);
        }
        self.tags
            .extend(strings(maindata.get("tags")).map(ToOwned::to_owned));
        for tag in strings(maindata.get("tags_removed")) {
            self.tags.remove(tag);
        }
        if let Some(Value::Object(trackers)) = maindata.get("trackers") {
            for (url, hashes) in trackers {
                let hashes = strings(Some(hashes)).map(ToOwned::to_owned).collect();
                self.trackers.insert(url.clone(), hashes);
            }
        }
        for url in strings(maindata.get("trackers_removed")) {
            self.trackers.remove(url);
        }
        if let Some(Value::Object(server)) = maindata.get("server_state") {
            for (key, value) in server {
                self.server.insert(key.clone(), value.clone());
            }
        }
    }

    /// The `rid` to send with the next request.
    #[must_use]
    pub fn rid(&self) -> u64 {
        self.rid
    }

    pub fn torrents(&self) -> impl Iterator<Item = Torrent> + '_ {
        let hosts = self.hosts_by_hash();
        self.torrents.iter().map(move |(hash, map)| {
            Torrent::from_map(
                hash,
                map,
                hosts.get(hash.as_str()).cloned().unwrap_or_default(),
            )
        })
    }

    #[must_use]
    pub fn get(&self, hash: &str) -> Option<Torrent> {
        let map = self.torrents.get(hash)?;
        let hosts = self.hosts_by_hash().remove(hash).unwrap_or_default();
        Some(Torrent::from_map(hash, map, hosts))
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.torrents.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.torrents.is_empty()
    }

    /// The category tree with torrent counts. Categories a torrent uses but
    /// the engine does not list are included.
    #[must_use]
    pub fn categories(&self) -> Vec<CategoryNode> {
        let used: Vec<&str> = self
            .torrents
            .values()
            .filter_map(|map| map.get("category").and_then(Value::as_str))
            .filter(|category| !category.is_empty())
            .collect();
        let paths: BTreeSet<&str> = self
            .categories
            .keys()
            .map(String::as_str)
            .chain(used.iter().copied())
            .collect();
        category::tree(paths, &used)
    }

    /// The save path the engine sets for `category`, empty for its default.
    #[must_use]
    pub fn category_path(&self, category: &str) -> String {
        self.categories
            .get(category)
            .and_then(|map| map.get("savePath"))
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned()
    }

    #[must_use]
    pub fn tags(&self) -> Vec<String> {
        self.tags.iter().cloned().collect()
    }

    /// Tracker hosts and how many torrents use each.
    #[must_use]
    pub fn trackers(&self) -> Vec<(String, usize)> {
        let mut by_host: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
        for (url, hashes) in &self.trackers {
            by_host
                .entry(host(url))
                .or_default()
                .extend(hashes.iter().map(String::as_str));
        }
        by_host
            .into_iter()
            .map(|(host, hashes)| (host.to_owned(), hashes.len()))
            .collect()
    }

    #[must_use]
    pub fn server(&self) -> ServerState {
        ServerState::from_map(&self.server)
    }

    fn hosts_by_hash(&self) -> HashMap<&str, Vec<String>> {
        let mut hosts: HashMap<&str, Vec<String>> = HashMap::new();
        for (url, hashes) in &self.trackers {
            let host = host(url);
            for hash in hashes {
                let list = hosts.entry(hash.as_str()).or_default();
                if !list.iter().any(|h| h == host) {
                    list.push(host.to_owned());
                }
            }
        }
        hosts
    }
}

/// One `sync/maindata` round: asks for what changed since the model's `rid`.
///
/// # Errors
/// The session's errors, or [`ApiError::Decode`] for an answer that is not JSON.
pub fn sync(session: &Session, model: &mut Model) -> Result<(), ApiError> {
    let rid = model.rid().to_string();
    let body = session.get("/api/v2/sync/maindata", &[("rid", &rid)])?;
    let maindata: Value =
        serde_json::from_str(&body).map_err(|err| ApiError::Decode(err.to_string()))?;
    model.apply(&maindata);
    Ok(())
}

fn merge_each(target: &mut BTreeMap<String, Map<String, Value>>, update: Option<&Value>) {
    let Some(Value::Object(update)) = update else {
        return;
    };
    for (key, fields) in update {
        let Value::Object(fields) = fields else {
            continue;
        };
        let entry = target.entry(key.clone()).or_default();
        for (field, value) in fields {
            entry.insert(field.clone(), value.clone());
        }
    }
}

fn strings(value: Option<&Value>) -> impl Iterator<Item = &str> {
    value
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
}

fn host(url: &str) -> &str {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    let authority = rest.split('/').next().unwrap_or_default();
    if let Some(bracketed) = authority.strip_prefix('[') {
        return bracketed.split(']').next().unwrap_or_default();
    }
    authority.split(':').next().unwrap_or_default()
}
