//! The `BitTorrent` engine (`librqbit`) and the [`Store`] beside it. One
//! [`Engine`] per process, shared by the window, the control socket and the
//! API; clones are handles to the same engine.

mod add;
mod adding;
mod categories;
mod relocate;
pub mod state;
mod storage;
pub mod ticker;

use std::collections::{BTreeSet, HashMap, HashSet};
use std::fmt::Write as _;
use std::net::{Ipv6Addr, SocketAddr};
use std::num::NonZeroU32;
use std::path::{Component, Path, PathBuf};
use std::str::FromStr;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use jiff::Timestamp;
use librqbit::api::TorrentIdOrHash;
use librqbit::dht::{DhtPersistenceConfig, Id20};
use librqbit::limits::LimitsConfig;
use librqbit::storage::StorageFactoryExt as _;
use librqbit::{
    DhtSessionConfig, ListenerMode, ListenerOptions, ManagedTorrent, Session, SessionOptions,
    SessionPersistenceConfig,
};
use tokio::task::AbortHandle;

pub use add::{AddRequest, AddSource, Inspected};

use crate::config::{Adding, Config, Limits};
use crate::model::{self, ServerState, State, Torrent, Transfer};
use crate::paths::Paths;
use crate::store::{Entry, Pending, Store, StoreError};

const MIB: f64 = 1_048_576.0;

#[derive(Debug, thiserror::Error)]
pub enum EngineError {
    #[error("The torrent engine could not start: {0}")]
    Start(String),
    #[error("This torrent is already in the list.")]
    Exists(String),
    #[error("No torrent with hash {0}.")]
    NotFound(String),
    #[error("{0}")]
    Invalid(String),
    #[error("{0}")]
    Engine(String),
    #[error("Can't move the files: {0}")]
    Move(String),
    #[error(transparent)]
    Store(#[from] StoreError),
}

impl EngineError {
    fn engine(err: &anyhow::Error) -> Self {
        Self::Engine(format!("{err:#}"))
    }
}

/// The torrents and the engine's totals at one moment.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Snapshot {
    pub torrents: Vec<Torrent>,
    /// Created tags and the tags on torrents, sorted.
    pub tags: Vec<String>,
    pub server: ServerState,
}

/// One file of a torrent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileEntry {
    /// The torrent's own numbering, which `only_files` uses.
    pub index: usize,
    /// Inside the torrent's folder.
    pub path: PathBuf,
    pub size: u64,
    /// Bytes on disk.
    pub done: u64,
    pub wanted: bool,
}

/// One connected peer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Peer {
    pub address: String,
    pub client: Option<String>,
    /// Bytes this peer sent us.
    pub downloaded: u64,
    /// Bytes we sent this peer.
    pub uploaded: u64,
}

#[derive(Clone)]
pub struct Engine {
    inner: Arc<Inner>,
}

struct Inner {
    session: Arc<Session>,
    store: Mutex<Store>,
    store_path: PathBuf,
    default_dir: PathBuf,
    limits: Mutex<Limits>,
    fetches: Mutex<HashMap<String, AbortHandle>>,
    adding: Mutex<Adding>,
    /// The last good tracker list.
    trackers: Mutex<Vec<String>>,
    tracker_file: PathBuf,
    refresh: Mutex<Option<AbortHandle>>,
    /// `set_adding` is called from outside the runtime.
    runtime: tokio::runtime::Handle,
}

impl std::fmt::Debug for Engine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Engine")
            .field("store", &self.inner.store_path)
            .field("default_dir", &self.inner.default_dir)
            .finish_non_exhaustive()
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Bytes per second as librqbit takes them; `None` (unlimited) for 0 too.
fn rate(bps: Option<u64>) -> Option<NonZeroU32> {
    bps.and_then(|bps| NonZeroU32::new(u32::try_from(bps).unwrap_or(u32::MAX)))
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a speed is a small non-negative number of bytes"
)]
fn bytes_per_second(mib_per_second: f64) -> u64 {
    (mib_per_second.max(0.0) * MIB).round() as u64
}

#[expect(clippy::cast_precision_loss, reason = "a ratio needs no exact bytes")]
fn fraction(part: u64, whole: u64) -> f64 {
    if whole == 0 {
        0.0
    } else {
        part as f64 / whole as f64
    }
}

fn id_of(hash: &str) -> Result<Id20, EngineError> {
    Id20::from_str(hash).map_err(|_| EngineError::NotFound(hash.to_owned()))
}

/// A torrent's name as a folder name: one plain path segment.
fn folder_name(name: &str) -> Result<&Path, EngineError> {
    let path = Path::new(name);
    let mut parts = path.components();
    match (parts.next(), parts.next()) {
        (Some(Component::Normal(_)), None) => Ok(path),
        _ => Err(EngineError::Invalid(format!(
            "The torrent's name \"{name}\" is not a valid folder name."
        ))),
    }
}

/// Where a torrent lives. librqbit's output folder is the torrent's own
/// folder when it has a file list, and the save path when it is one file.
struct Placement {
    save_path: PathBuf,
    content_path: PathBuf,
}

fn placement(handle: &ManagedTorrent) -> Placement {
    let output = handle.output_folder().to_path_buf();
    let metadata = handle.metadata.load();
    let Some(metadata) = metadata.as_ref() else {
        return Placement {
            save_path: output.clone(),
            content_path: output,
        };
    };
    if metadata.info.info().length.is_none() {
        Placement {
            save_path: output
                .parent()
                .map_or_else(|| output.clone(), Path::to_path_buf),
            content_path: output,
        }
    } else {
        let file = metadata
            .file_infos
            .first()
            .map(|file| file.relative_filename.clone())
            .unwrap_or_default();
        Placement {
            content_path: output.join(file),
            save_path: output,
        }
    }
}

pub(crate) fn magnet_uri(hash: &str, name: &str, trackers: &[String]) -> String {
    let mut uri = format!("magnet:?xt=urn:btih:{hash}&dn={}", percent(name));
    for tracker in trackers {
        uri.push_str("&tr=");
        uri.push_str(&percent(tracker));
    }
    uri
}

fn percent(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
            out.push(char::from(byte));
        } else {
            let _ = write!(out, "%{byte:02X}");
        }
    }
    out
}

impl Engine {
    /// Starts librqbit with seedfast's folders and settings and brings the
    /// store in line with it: a torrent the store never heard of is kept,
    /// uncategorised and added now, and every pending magnet fetches again.
    ///
    /// # Errors
    /// The store cannot be read, or librqbit cannot start (port taken,
    /// unreadable persistence).
    pub async fn start(paths: &Paths, config: &Config) -> Result<Self, EngineError> {
        let store_path = paths.store_file();
        let mut store = Store::load(&store_path)?;
        store.fold_checkpoints();
        let engine_dir = paths.engine_dir();
        std::fs::create_dir_all(&engine_dir)
            .map_err(|err| EngineError::Start(format!("{}: {err}", engine_dir.display())))?;
        let default_dir = config.download_dir(paths);
        let tracker_file = paths.tracker_list_file();
        let (down, up) = config.limits.current();
        let options = SessionOptions {
            dht: config.engine.dht.then(|| DhtSessionConfig {
                persistence: Some(DhtPersistenceConfig {
                    config_filename: Some(engine_dir.join("dht.json")),
                    ..DhtPersistenceConfig::default()
                }),
                ..DhtSessionConfig::default()
            }),
            fastresume: true,
            default_storage_factory: Some(storage::Factory::default().boxed()),
            persistence: Some(SessionPersistenceConfig::Json {
                folder: Some(engine_dir),
            }),
            listen: Some(ListenerOptions {
                mode: ListenerMode::TcpAndUtp,
                listen_addr: SocketAddr::from((Ipv6Addr::UNSPECIFIED, config.engine.listen_port)),
                enable_upnp_port_forwarding: config.engine.upnp,
                ..ListenerOptions::default()
            }),
            ratelimits: LimitsConfig {
                download_bps: rate(down),
                upload_bps: rate(up),
            },
            disable_local_service_discovery: !config.engine.lsd,
            client_name_and_version: Some(format!("seedfast {}", env!("CARGO_PKG_VERSION"))),
            ..SessionOptions::default()
        };
        let session = Session::new_with_opts(default_dir.clone(), options)
            .await
            .map_err(|err| EngineError::Start(format!("{err:#}")))?;
        let engine = Self {
            inner: Arc::new(Inner {
                session,
                store: Mutex::new(store),
                store_path,
                default_dir,
                limits: Mutex::new(config.limits),
                fetches: Mutex::new(HashMap::new()),
                adding: Mutex::new(config.adding.clone()),
                trackers: Mutex::new(adding::cached(&tracker_file)),
                tracker_file,
                refresh: Mutex::new(None),
                runtime: tokio::runtime::Handle::current(),
            }),
        };
        engine.start_refresh();
        engine.recover().await;
        engine.adopt_unknown(Timestamp::now())?;
        let pending: Vec<String> = engine.store().pending.keys().cloned().collect();
        for hash in pending {
            engine.spawn_fetch(hash, Vec::new());
        }
        Ok(engine)
    }

    /// Stops every torrent and the engine; the store is saved first.
    ///
    /// # Errors
    /// The store cannot be saved. The engine stops anyway.
    pub async fn stop(self) -> Result<(), EngineError> {
        for (_, fetch) in lock(&self.inner.fetches).drain() {
            fetch.abort();
        }
        if let Some(refresh) = lock(&self.inner.refresh).take() {
            refresh.abort();
        }
        let handles = self.handles();
        for handle in &handles {
            self.fold_counters(handle);
        }
        let saved = self.save();
        self.inner.session.stop().await;
        saved
    }

    pub(crate) fn store(&self) -> MutexGuard<'_, Store> {
        lock(&self.inner.store)
    }

    pub(crate) fn save(&self) -> Result<(), EngineError> {
        let store = self.store();
        store.save(&self.inner.store_path)?;
        Ok(())
    }

    fn handles(&self) -> Vec<Arc<ManagedTorrent>> {
        self.inner
            .session
            .with_torrents(|torrents| torrents.map(|(_, handle)| handle.clone()).collect())
    }

    fn handle(&self, hash: &str) -> Result<Arc<ManagedTorrent>, EngineError> {
        self.inner
            .session
            .get(TorrentIdOrHash::Hash(id_of(hash)?))
            .ok_or_else(|| EngineError::NotFound(hash.to_owned()))
    }

    fn adopt_unknown(&self, now: Timestamp) -> Result<(), EngineError> {
        let held: HashSet<String> = self
            .handles()
            .iter()
            .map(|handle| handle.info_hash().as_string())
            .collect();
        {
            let mut store = self.store();
            let store = &mut *store;
            for hash in &held {
                let pending = store.pending.remove(hash);
                store
                    .entries
                    .entry(hash.clone())
                    .or_insert_with(|| match pending {
                        Some(pending) => {
                            Self::new_entry(pending.category, pending.tags, pending.added_on)
                        }
                        None => Self::new_entry(String::new(), BTreeSet::new(), now),
                    });
            }
            store.entries.retain(|hash, _| {
                held.contains(hash)
                    || store.pending.contains_key(hash)
                    || store.recovering.contains_key(hash)
            });
        }
        self.save()
    }

    /// The engine holds this torrent, or is fetching its metadata.
    #[must_use]
    pub fn lookup(&self, hash: &str) -> bool {
        self.store().pending.contains_key(hash)
            || id_of(hash)
                .ok()
                .and_then(|id| self.inner.session.get(TorrentIdOrHash::Hash(id)))
                .is_some()
    }

    #[must_use]
    pub fn snapshot(&self) -> Snapshot {
        let handles = self.handles();
        let store = self.store();
        let mut torrents: Vec<Torrent> = handles
            .iter()
            .map(|handle| Self::torrent(handle, &store))
            .collect();
        let held: HashSet<String> = torrents.iter().map(|t| t.hash.clone()).collect();
        torrents.extend(
            store
                .pending
                .iter()
                .filter(|(hash, _)| !held.contains(*hash))
                .map(|(hash, pending)| self.pending_torrent(hash, pending, &store)),
        );
        let tags: Vec<String> = store
            .tags
            .iter()
            .cloned()
            .chain(model::tags(&torrents))
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        drop(store);
        let stats = self.inner.session.stats_snapshot();
        let limits = *lock(&self.inner.limits);
        let (dl_rate_limit, up_rate_limit) = limits.current();
        Snapshot {
            torrents,
            tags,
            server: ServerState {
                dl_info_speed: bytes_per_second(stats.download_speed.mbps),
                up_info_speed: bytes_per_second(stats.upload_speed.mbps),
                dl_rate_limit,
                up_rate_limit,
                use_alt_speed_limits: limits.alt_on,
            },
        }
    }

    fn torrent(handle: &ManagedTorrent, store: &Store) -> Torrent {
        let hash = handle.info_hash().as_string();
        let stats = handle.stats();
        let entry = store.entries.get(&hash).cloned().unwrap_or_default();
        let live = stats.live.as_ref();
        let dlspeed = live.map_or(0, |l| bytes_per_second(l.download_speed.mbps));
        let upspeed = live.map_or(0, |l| bytes_per_second(l.upload_speed.mbps));
        let peers = live.map(|l| &l.snapshot.peer_stats);
        let seeds = peers.map_or(0, |p| p.live_seeders);
        let connected = peers.map_or(0, |p| p.live);
        let uploaded = entry.uploaded_base + stats.uploaded_bytes;
        let downloaded = entry.downloaded_base + live.map_or(0, |l| l.snapshot.fetched_bytes);
        let size = stats.total_bytes;
        let completed = stats.progress_bytes.min(size);
        let phase = state::derive(state::Sample {
            phase: &stats.state,
            finished: stats.finished,
            error: stats.error.as_deref(),
            down_bps: dlspeed,
            up_bps: upspeed,
        });
        let name = handle.name().unwrap_or_else(|| hash.clone());
        let tracker_urls = tracker_urls(handle);
        let mut trackers: Vec<String> = tracker_urls
            .iter()
            .map(|url| model::host(url).to_owned())
            .collect();
        trackers.dedup();
        let place = placement(handle);
        Torrent {
            magnet_uri: magnet_uri(&hash, &name, &tracker_urls),
            hash,
            name,
            size,
            progress: if size == 0 {
                if stats.finished { 1.0 } else { 0.0 }
            } else {
                fraction(completed, size)
            },
            state: phase,
            dlspeed,
            upspeed,
            eta: (dlspeed > 0 && !stats.finished).then(|| (size - completed) / dlspeed),
            ratio: fraction(uploaded, downloaded.max(completed)),
            num_seeds: u64::from(seeds),
            num_leechs: u64::from(connected.saturating_sub(seeds)),
            category: entry.category,
            tags: entry.tags.into_iter().collect(),
            added_on: entry.added_on,
            completion_on: entry.completed_on,
            last_activity: entry.last_activity,
            save_path: place.save_path,
            content_path: place.content_path,
            downloaded,
            uploaded,
            completed,
            seeding_time: entry.seeding_seconds,
            trackers,
            has_metadata: true,
            error: stats.error.filter(|_| phase.is_errored()),
        }
    }

    fn pending_torrent(&self, hash: &str, pending: &Pending, store: &Store) -> Torrent {
        let name = librqbit::Magnet::parse(&pending.magnet)
            .ok()
            .and_then(|magnet| magnet.name)
            .unwrap_or_else(|| hash.to_owned());
        let save_path = pending
            .save_path
            .clone()
            .unwrap_or_else(|| store.folder_for(&pending.category, &self.inner.default_dir));
        Torrent {
            hash: hash.to_owned(),
            content_path: save_path.join(&name),
            name,
            state: State::MetaDl,
            category: pending.category.clone(),
            tags: pending.tags.iter().cloned().collect(),
            added_on: pending.added_on,
            save_path,
            magnet_uri: pending.magnet.clone(),
            has_metadata: false,
            ..Torrent::default()
        }
    }

    /// Moves librqbit's counters of a running torrent into the store's
    /// totals, before something resets them (stop, move, recheck, exit).
    fn fold_counters(&self, handle: &ManagedTorrent) {
        let stats = handle.stats();
        let hash = handle.info_hash().as_string();
        let mut store = self.store();
        let entry = store.entry_or_default(&hash, Timestamp::now());
        let (uploaded, downloaded) = stats
            .live
            .as_ref()
            .map_or((entry.uploaded_live, entry.downloaded_live), |live| {
                (stats.uploaded_bytes, live.snapshot.fetched_bytes)
            });
        entry.uploaded_base += uploaded;
        entry.downloaded_base += downloaded;
        entry.uploaded_live = 0;
        entry.downloaded_live = 0;
    }

    /// Notes the running counters in the store, so a kill loses none of
    /// them: the next start folds them into the totals.
    pub(crate) fn checkpoint_counters(&self) {
        let handles = self.handles();
        let mut store = self.store();
        for handle in &handles {
            let stats = handle.stats();
            let Some(live) = stats.live.as_ref() else {
                continue;
            };
            if let Some(entry) = store.entries.get_mut(&handle.info_hash().as_string()) {
                entry.uploaded_live = stats.uploaded_bytes;
                entry.downloaded_live = live.snapshot.fetched_bytes;
            }
        }
    }

    /// # Errors
    /// A hash is unknown, or librqbit refuses.
    pub async fn start_torrents(&self, hashes: &[String]) -> Result<(), EngineError> {
        for hash in hashes {
            if self.store().pending.contains_key(hash) {
                continue;
            }
            let handle = self.handle(hash)?;
            if handle.is_paused() || handle.with_state(|s| s.name() == "error") {
                self.inner
                    .session
                    .unpause(&handle)
                    .await
                    .map_err(|err| EngineError::engine(&err))?;
            }
        }
        Ok(())
    }

    /// # Errors
    /// A hash is unknown, or librqbit refuses.
    pub async fn stop_torrents(&self, hashes: &[String]) -> Result<(), EngineError> {
        for hash in hashes {
            if self.store().pending.contains_key(hash) {
                continue;
            }
            let handle = self.handle(hash)?;
            if !handle.is_paused() {
                self.fold_counters(&handle);
                self.inner
                    .session
                    .pause(&handle)
                    .await
                    .map_err(|err| EngineError::engine(&err))?;
            }
        }
        self.save()
    }

    /// Removes the torrents, and their files with `with_files`. Files that
    /// were already gone or could not be removed do not stop the removal;
    /// they come back as a warning. The store is saved however it ends.
    ///
    /// # Errors
    /// A hash is unknown, or librqbit keeps a torrent it could not remove.
    pub async fn delete(
        &self,
        hashes: &[String],
        with_files: bool,
    ) -> Result<Option<String>, EngineError> {
        let mut tally = Leftovers::default();
        let outcome = self.delete_each(hashes, with_files, &mut tally).await;
        let saved = self.save();
        outcome?;
        saved?;
        let mut warnings = Vec::new();
        if tally.already_gone > 0 {
            warnings.push(format!("{} file(s) were already gone", tally.already_gone));
        }
        if tally.left_behind > 0 {
            warnings.push(format!(
                "{} file(s) could not be removed",
                tally.left_behind
            ));
        }
        Ok((!warnings.is_empty()).then(|| warnings.join("; ")))
    }

    async fn delete_each(
        &self,
        hashes: &[String],
        with_files: bool,
        tally: &mut Leftovers,
    ) -> Result<(), EngineError> {
        for hash in hashes {
            let was_pending = {
                let mut store = self.store();
                let was_pending = store.pending.remove(hash).is_some();
                if was_pending {
                    store.entries.remove(hash);
                }
                was_pending
            };
            if was_pending {
                if let Some(fetch) = lock(&self.inner.fetches).remove(hash) {
                    fetch.abort();
                }
                continue;
            }
            let handle = self.handle(hash)?;
            let files = if with_files {
                content_files(&handle)
            } else {
                Vec::new()
            };
            tally.already_gone += files.iter().filter(|file| !file.exists()).count();
            let id = handle.info_hash();
            drop(handle);
            if let Err(err) = self
                .inner
                .session
                .delete(TorrentIdOrHash::Hash(id), with_files)
                .await
            {
                if self.inner.session.get(TorrentIdOrHash::Hash(id)).is_some() {
                    return Err(EngineError::engine(&err));
                }
                log::warn!("{hash} removed with an error: {err:#}");
            }
            tally.left_behind += files.iter().filter(|file| file.exists()).count();
            self.store().entries.remove(hash);
        }
        Ok(())
    }

    /// # Errors
    /// The store cannot be saved.
    pub fn set_category(&self, hashes: &[String], category: &str) -> Result<(), EngineError> {
        self.edit(hashes, |cat, _| category.clone_into(cat))
    }

    /// # Errors
    /// The store cannot be saved.
    pub fn add_tags(&self, hashes: &[String], tags: &BTreeSet<String>) -> Result<(), EngineError> {
        self.edit(hashes, |_, have| have.extend(tags.iter().cloned()))
    }

    /// # Errors
    /// The store cannot be saved.
    pub fn remove_tags(
        &self,
        hashes: &[String],
        tags: &BTreeSet<String>,
    ) -> Result<(), EngineError> {
        self.edit(hashes, |_, have| have.retain(|tag| !tags.contains(tag)))
    }

    /// # Errors
    /// The store cannot be saved.
    pub fn create_tags(&self, tags: &BTreeSet<String>) -> Result<(), EngineError> {
        self.store().tags.extend(tags.iter().cloned());
        self.save()
    }

    /// Forgets the tags and takes them off every torrent.
    ///
    /// # Errors
    /// The store cannot be saved.
    pub fn delete_tags(&self, tags: &BTreeSet<String>) -> Result<(), EngineError> {
        {
            let mut store = self.store();
            store.tags.retain(|tag| !tags.contains(tag));
            for entry in store.entries.values_mut() {
                entry.tags.retain(|tag| !tags.contains(tag));
            }
            for pending in store.pending.values_mut() {
                pending.tags.retain(|tag| !tags.contains(tag));
            }
        }
        self.save()
    }

    #[must_use]
    pub fn transfer(&self) -> Transfer {
        let stats = self.inner.session.stats_snapshot();
        let dht = self.inner.session.get_dht().map(|dht| {
            let stats = dht.stats();
            stats.routing_table_size + stats.routing_table_size_v6
        });
        Transfer {
            connected: dht.is_none_or(|nodes| nodes > 0),
            dl_speed: bytes_per_second(stats.download_speed.mbps),
            up_speed: bytes_per_second(stats.upload_speed.mbps),
            dl_data: stats.counters.fetched_bytes,
            up_data: stats.counters.uploaded_bytes,
            dht_nodes: dht.unwrap_or(0) as u64,
        }
    }

    fn edit(
        &self,
        hashes: &[String],
        change: impl Fn(&mut String, &mut BTreeSet<String>),
    ) -> Result<(), EngineError> {
        {
            let mut store = self.store();
            let now = Timestamp::now();
            for hash in hashes {
                if let Some(pending) = store.pending.get_mut(hash) {
                    change(&mut pending.category, &mut pending.tags);
                } else if self.lookup_held(hash) {
                    let entry = store.entry_or_default(hash, now);
                    change(&mut entry.category, &mut entry.tags);
                }
            }
        }
        self.save()
    }

    fn lookup_held(&self, hash: &str) -> bool {
        id_of(hash)
            .ok()
            .and_then(|id| self.inner.session.get(TorrentIdOrHash::Hash(id)))
            .is_some()
    }

    /// Downloads only these files (indexes into the torrent's list).
    ///
    /// # Errors
    /// The hash is unknown, or librqbit refuses.
    pub async fn set_only_files(&self, hash: &str, files: &[usize]) -> Result<(), EngineError> {
        if let Some(pending) = self.store().pending.get_mut(hash) {
            pending.only_files = Some(files.to_vec());
            return Ok(());
        }
        let handle = self.handle(hash)?;
        let wanted: HashSet<usize> = files.iter().copied().collect();
        self.inner
            .session
            .update_only_files(&handle, &wanted)
            .await
            .map_err(|err| EngineError::engine(&err))
    }

    pub fn set_limits(&self, limits: &Limits) {
        let (down, up) = limits.current();
        self.inner.session.ratelimits.set_download_bps(rate(down));
        self.inner.session.ratelimits.set_upload_bps(rate(up));
        *lock(&self.inner.limits) = *limits;
    }

    /// The torrent's files; empty while its metadata is on its way.
    #[must_use]
    pub fn files(&self, hash: &str) -> Vec<FileEntry> {
        let Ok(handle) = self.handle(hash) else {
            return Vec::new();
        };
        let metadata = handle.metadata.load();
        let Some(metadata) = metadata.as_ref() else {
            return Vec::new();
        };
        let progress = handle.stats().file_progress;
        let wanted: Option<HashSet<usize>> =
            handle.only_files().map(|only| only.into_iter().collect());
        metadata
            .file_infos
            .iter()
            .enumerate()
            .filter(|(_, file)| !file.attrs.padding)
            .map(|(index, file)| FileEntry {
                index,
                path: file.relative_filename.clone(),
                size: file.len,
                done: progress.get(index).copied().unwrap_or_default(),
                wanted: wanted.as_ref().is_none_or(|w| w.contains(&index)),
            })
            .collect()
    }

    /// Connected peers; empty unless the torrent runs.
    #[must_use]
    pub fn peers(&self, hash: &str) -> Vec<Peer> {
        let Some(live) = self.handle(hash).ok().and_then(|handle| handle.live()) else {
            return Vec::new();
        };
        let mut peers: Vec<Peer> = live
            // The filter type is private to librqbit.
            .per_peer_stats_snapshot(
                #[allow(clippy::default_trait_access)]
                Default::default(),
            )
            .peers
            .into_iter()
            .map(|(address, stats)| Peer {
                address,
                client: stats.client_name,
                downloaded: stats.counters.fetched_bytes,
                uploaded: stats.counters.uploaded_bytes,
            })
            .collect();
        peers.sort_by(|a, b| a.address.cmp(&b.address));
        peers
    }

    /// Which pieces are on disk; empty unless the torrent runs.
    #[must_use]
    pub fn pieces(&self, hash: &str) -> Vec<bool> {
        let api = librqbit::Api::new(self.inner.session.clone(), None);
        let Ok(id) = id_of(hash) else {
            return Vec::new();
        };
        api.api_dump_haves(TorrentIdOrHash::Hash(id))
            .map(|(have, count)| {
                have.iter()
                    .take(usize::try_from(count).unwrap_or(usize::MAX))
                    .map(|bit| *bit)
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Tracker URLs, sorted.
    #[must_use]
    pub fn trackers(&self, hash: &str) -> Vec<String> {
        let Ok(handle) = self.handle(hash) else {
            return Vec::new();
        };
        tracker_urls(&handle)
    }

    /// Categories the store knows, by path.
    #[must_use]
    pub fn categories(&self) -> Vec<String> {
        self.store().categories.keys().cloned().collect()
    }

    fn new_entry(category: String, tags: BTreeSet<String>, added_on: Timestamp) -> Entry {
        Entry {
            category,
            tags,
            added_on,
            ..Entry::default()
        }
    }
}

#[derive(Default)]
struct Leftovers {
    already_gone: usize,
    left_behind: usize,
}

/// Every tracker the torrent announces to, sorted.
fn tracker_urls(handle: &ManagedTorrent) -> Vec<String> {
    let mut urls: Vec<String> = handle
        .shared()
        .trackers
        .iter()
        .map(ToString::to_string)
        .collect();
    urls.sort();
    urls
}

/// Every file of the torrent on disk, padding files left out.
fn content_files(handle: &ManagedTorrent) -> Vec<PathBuf> {
    let output = handle.output_folder().to_path_buf();
    let metadata = handle.metadata.load();
    metadata
        .as_ref()
        .map(|metadata| {
            metadata
                .file_infos
                .iter()
                .filter(|file| !file.attrs.padding)
                .map(|file| output.join(&file.relative_filename))
                .collect()
        })
        .unwrap_or_default()
}
