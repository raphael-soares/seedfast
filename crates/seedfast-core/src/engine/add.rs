//! Adding torrents. A `.torrent` goes straight into the engine; a magnet
//! waits in the store as [`Pending`] while a background task fetches its
//! metadata, then goes in as a `.torrent` would.

use std::collections::BTreeSet;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::time::Duration;

use jiff::Timestamp;
use librqbit::{AddTorrent, AddTorrentOptions, AddTorrentResponse, ListOnlyResponse};

use super::{Engine, EngineError, FileEntry, adding, folder_name, lock};
use crate::magnet::info_hash_of_magnet;
use crate::store::Pending;
use crate::torrent_file::info_hash_of_file;

/// A failed metadata fetch tries again after this long.
const FETCH_RETRY: Duration = Duration::from_secs(60);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AddSource {
    Magnet(String),
    /// The bytes of a `.torrent` file.
    Bytes(Vec<u8>),
}

impl AddSource {
    /// # Errors
    /// Not a magnet link with an info-hash, or not a torrent file.
    pub fn info_hash(&self) -> Result<String, EngineError> {
        match self {
            Self::Magnet(uri) => info_hash_of_magnet(uri)
                .ok_or_else(|| EngineError::Invalid("This is not a magnet link.".to_owned())),
            Self::Bytes(bytes) => info_hash_of_file(bytes)
                .map_err(|err| EngineError::Invalid(format!("This is not a torrent file: {err}"))),
        }
    }

    fn to_librqbit(&self) -> AddTorrent<'static> {
        match self {
            Self::Magnet(uri) => AddTorrent::from_url(uri.clone()),
            Self::Bytes(bytes) => AddTorrent::from_bytes(bytes.clone()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AddRequest {
    pub source: AddSource,
    pub category: String,
    pub tags: BTreeSet<String>,
    /// `None` uses the category's folder.
    pub save_path: Option<PathBuf>,
    /// `None` downloads every file.
    pub only_files: Option<Vec<usize>>,
    pub stopped: bool,
    /// Peers to try besides the trackers and the DHT.
    pub peers: Vec<SocketAddr>,
    /// Import: no skip patterns, no extra trackers, no copy.
    pub as_is: bool,
}

impl AddRequest {
    #[must_use]
    pub fn new(source: AddSource) -> Self {
        Self {
            source,
            category: String::new(),
            tags: BTreeSet::new(),
            save_path: None,
            only_files: None,
            stopped: false,
            peers: Vec::new(),
            as_is: false,
        }
    }
}

/// What a torrent holds, read without adding it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Inspected {
    pub hash: String,
    pub name: String,
    pub files: Vec<FileEntry>,
    /// The `.torrent` file, to add it without fetching the metadata again.
    pub torrent_bytes: Vec<u8>,
}

fn inspected(list: &ListOnlyResponse) -> Inspected {
    let files = list
        .info
        .iter_file_details()
        .enumerate()
        .filter(|(_, file)| !file.attrs().padding)
        .map(|(index, file)| FileEntry {
            index,
            path: file.filename.to_pathbuf(),
            size: file.len,
            done: 0,
            wanted: list.only_files.as_ref().is_none_or(|w| w.contains(&index)),
        })
        .collect();
    Inspected {
        hash: list.info_hash.as_string(),
        name: list
            .info
            .name()
            .map_or_else(|| list.info_hash.as_string(), std::borrow::Cow::into_owned),
        files,
        torrent_bytes: list.torrent_bytes.to_vec(),
    }
}

/// Where a torrent goes and how it starts.
pub(super) struct Placing {
    pub(super) category: String,
    pub(super) tags: BTreeSet<String>,
    pub(super) save_path: Option<PathBuf>,
    pub(super) only_files: Option<Vec<usize>>,
    pub(super) stopped: bool,
    pub(super) added_on: Timestamp,
    /// Besides the torrent's own.
    pub(super) trackers: Vec<String>,
    /// The `[adding]` settings do not apply.
    pub(super) as_is: bool,
}

/// The files left once `patterns` took theirs; `None` when they took none.
fn unskipped(patterns: &[String], list: &ListOnlyResponse) -> Option<Vec<usize>> {
    let mut any = false;
    let kept = list
        .info
        .iter_file_details()
        .enumerate()
        .filter(|(_, file)| !file.attrs().padding)
        .filter(|(_, file)| {
            let skip = adding::skipped(patterns, &file.filename.to_pathbuf());
            any |= skip;
            !skip
        })
        .map(|(index, _)| index)
        .collect();
    any.then_some(kept)
}

impl Engine {
    async fn list_only(
        &self,
        source: &AddSource,
        peers: &[SocketAddr],
    ) -> Result<ListOnlyResponse, EngineError> {
        let options = AddTorrentOptions {
            list_only: true,
            initial_peers: (!peers.is_empty()).then(|| peers.to_vec()),
            ..AddTorrentOptions::default()
        };
        match self
            .inner
            .session
            .add_torrent(source.to_librqbit(), Some(options))
            .await
        {
            Ok(AddTorrentResponse::ListOnly(list)) => Ok(list),
            Ok(_) => Err(EngineError::Engine(
                "The engine added a torrent it was asked to list.".to_owned(),
            )),
            Err(err) => Err(EngineError::Invalid(format!("{err:#}"))),
        }
    }

    /// Reads the torrent's name and files. A magnet asks peers for its
    /// metadata first, which can take long or never end: run it where it can
    /// be cancelled. Files the skip patterns match come back not wanted.
    ///
    /// # Errors
    /// Not a torrent, or the metadata could not be fetched.
    pub async fn inspect(&self, source: AddSource) -> Result<Inspected, EngineError> {
        let list = self.list_only(&source, &[]).await?;
        let patterns = lock(&self.inner.adding).skip_patterns.clone();
        let mut inspected = inspected(&list);
        for file in &mut inspected.files {
            if adding::skipped(&patterns, &file.path) {
                file.wanted = false;
            }
        }
        Ok(inspected)
    }

    /// Adds a torrent and returns its hash. A magnet returns at once and is
    /// listed as fetching its metadata until it arrives.
    ///
    /// # Errors
    /// [`EngineError::Exists`] when the engine already holds it (nothing is
    /// touched then), [`EngineError::Invalid`] for a bad source, or librqbit
    /// refuses.
    pub async fn add(&self, request: AddRequest) -> Result<String, EngineError> {
        let hash = request.source.info_hash()?;
        if self.lookup(&hash) {
            return Err(EngineError::Exists(hash));
        }
        let now = Timestamp::now();
        match request.source {
            AddSource::Magnet(magnet) => {
                self.store().pending.insert(
                    hash.clone(),
                    Pending {
                        magnet,
                        category: request.category,
                        tags: request.tags,
                        save_path: request.save_path,
                        only_files: request.only_files,
                        stopped: request.stopped,
                        added_on: now,
                        as_is: request.as_is,
                    },
                );
                self.save()?;
                self.spawn_fetch(hash.clone(), request.peers);
                Ok(hash)
            }
            AddSource::Bytes(bytes) => {
                let placing = Placing {
                    category: request.category,
                    tags: request.tags,
                    save_path: request.save_path,
                    only_files: request.only_files,
                    stopped: request.stopped,
                    added_on: now,
                    trackers: Vec::new(),
                    as_is: request.as_is,
                };
                self.add_bytes(&hash, bytes, placing, &request.peers)
                    .await?;
                Ok(hash)
            }
        }
    }

    /// Adds a `.torrent` the way the `[adding]` settings say, unless the
    /// placing is as-is.
    async fn add_bytes(
        &self,
        hash: &str,
        bytes: Vec<u8>,
        mut placing: Placing,
        peers: &[SocketAddr],
    ) -> Result<(), EngineError> {
        let source = AddSource::Bytes(bytes);
        let list = self.list_only(&source, &[]).await?;
        let name = list.info.name().map(std::borrow::Cow::into_owned);
        let mut copy_dir = None;
        if !placing.as_is {
            let adding = lock(&self.inner.adding).clone();
            if placing.only_files.is_none() {
                placing.only_files = unskipped(&adding.skip_patterns, &list);
            }
            if !list.info.info().private {
                placing.trackers = self.extra_trackers();
            }
            copy_dir = Some(adding.torrent_copy_dir).filter(|dir| !dir.as_os_str().is_empty());
        }
        let save_path = placing.save_path.clone().unwrap_or_else(|| {
            self.store()
                .folder_for(&placing.category, &self.inner.default_dir)
        });
        let output = if list.info.info().length.is_none() {
            save_path.join(folder_name(name.as_deref().unwrap_or_default())?)
        } else {
            save_path
        };
        self.add_at(hash, &source, output, placing, peers).await?;
        if let (Some(dir), AddSource::Bytes(bytes)) = (copy_dir, source) {
            let name = name.unwrap_or_else(|| hash.to_owned());
            let hash = hash.to_owned();
            let written = tokio::task::spawn_blocking(move || {
                adding::write_copy(&dir, &name, &hash, &bytes)
                    .map_err(|err| format!("{}: {err}", dir.display()))
            })
            .await;
            match written {
                Ok(Ok(())) => {}
                Ok(Err(why)) => log::warn!("The torrent file was not copied: {why}"),
                Err(err) => log::warn!("The torrent file was not copied: {err}"),
            }
        }
        Ok(())
    }

    /// Adds `source` with its files in `output` (librqbit's output folder)
    /// and records it in the store.
    pub(super) async fn add_at(
        &self,
        hash: &str,
        source: &AddSource,
        output: PathBuf,
        placing: Placing,
        peers: &[SocketAddr],
    ) -> Result<(), EngineError> {
        let options = AddTorrentOptions {
            paused: placing.stopped,
            only_files: placing.only_files,
            overwrite: true,
            output_folder: Some(output.to_string_lossy().into_owned()),
            trackers: (!placing.trackers.is_empty()).then_some(placing.trackers),
            initial_peers: (!peers.is_empty()).then(|| peers.to_vec()),
            ..AddTorrentOptions::default()
        };
        let response = self
            .inner
            .session
            .add_torrent(source.to_librqbit(), Some(options))
            .await
            .map_err(|err| EngineError::engine(&err))?;
        if let AddTorrentResponse::AlreadyManaged(..) = response {
            return Err(EngineError::Exists(hash.to_owned()));
        }
        {
            let mut store = self.store();
            store.pending.remove(hash);
            store.recovering.remove(hash);
            let entry = store.entries.entry(hash.to_owned()).or_insert_with(|| {
                Self::new_entry(String::new(), BTreeSet::new(), placing.added_on)
            });
            entry.category = placing.category;
            entry.tags = placing.tags;
        }
        self.save()
    }

    pub(super) fn spawn_fetch(&self, hash: String, peers: Vec<SocketAddr>) {
        let engine = self.clone();
        let key = hash.clone();
        let task = tokio::spawn(async move { engine.fetch(&hash, peers).await });
        lock(&self.inner.fetches).insert(key, task.abort_handle());
    }

    async fn fetch(&self, hash: &str, peers: Vec<SocketAddr>) {
        loop {
            let Some(pending) = self.store().pending.get(hash).cloned() else {
                return;
            };
            let source = AddSource::Magnet(pending.magnet.clone());
            match self.list_only(&source, &peers).await {
                Ok(list) => {
                    let seen = if list.seen_peers.is_empty() {
                        peers.clone()
                    } else {
                        list.seen_peers.clone()
                    };
                    let placing = Placing {
                        category: pending.category,
                        tags: pending.tags,
                        save_path: pending.save_path,
                        only_files: pending.only_files,
                        stopped: pending.stopped,
                        added_on: pending.added_on,
                        trackers: Vec::new(),
                        as_is: pending.as_is,
                    };
                    match self
                        .add_bytes(hash, list.torrent_bytes.to_vec(), placing, &seen)
                        .await
                    {
                        Ok(()) | Err(EngineError::Exists(_)) => {
                            lock(&self.inner.fetches).remove(hash);
                            return;
                        }
                        Err(err) => log::warn!("{hash}: metadata arrived but adding failed: {err}"),
                    }
                }
                Err(err) => log::debug!("{hash}: metadata fetch failed: {err}"),
            }
            tokio::time::sleep(FETCH_RETRY).await;
        }
    }
}
