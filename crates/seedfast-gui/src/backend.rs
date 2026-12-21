//! The thread that runs the engine. It owns the engine and what seedfast
//! keeps beside it, runs what the window asks and reports back as
//! [`Event`]s.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use fastframe_shell::Waker;
use futures_util::future::select_all;
use jiff::Timestamp;
use seedfast_core::alerts::{Alert, Watch};
use seedfast_core::config::{Config, ConfigError};
use seedfast_core::control::{HostError, HostRequest};
use seedfast_core::disk;
use seedfast_core::engine::ticker::Ticker;
use seedfast_core::engine::{AddRequest, AddSource, Engine, EngineError, Inspected};
use seedfast_core::import::{self, ImportReport, Source};
use seedfast_core::paths::Paths;
use seedfast_core::secret::Secrets;
use tokio::signal::unix::{Signal, SignalKind, signal};
use tokio::sync::mpsc::{
    Receiver as HostReceiver, Sender as HostSender, UnboundedReceiver, UnboundedSender,
    unbounded_channel,
};
use tokio::task::AbortHandle;

use crate::gui_state::{self, GuiState};
use crate::snapshot::{DetailData, Snapshot};
use crate::theme::Themes;
use crate::ui::FolderPurpose;

const SNAPSHOT_VISIBLE: Duration = Duration::from_secs(1);
const SNAPSHOT_HIDDEN: Duration = Duration::from_secs(5);
const FREE_SPACE_EVERY: Duration = Duration::from_secs(10);
const TICK: Duration = Duration::from_secs(1);
const SHUTDOWN_GRACE: Duration = Duration::from_secs(2);
const WORKER_STOPPED: &str = "seedfast's background worker stopped. Restart seedfast.";
const NOT_RUNNING: &str = "The torrent engine is not running.";
/// Opens folders. In the Flatpak sandbox the runtime's `xdg-open` goes
/// through the `OpenURI` portal.
const OPENER: &str = "xdg-open";
/// The keyring item of the API password.
const API_SECRET: &str = "api";
/// Requests from the control socket waiting for the worker.
const HOST_QUEUE: usize = 8;
/// A `.torrent` larger than this is not a torrent file.
const TORRENT_FILE_LIMIT: u64 = 32 * 1024 * 1024;

/// One change to the torrents. An empty list means every torrent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Op {
    Start(Vec<String>),
    Stop(Vec<String>),
    Delete {
        hashes: Vec<String>,
        with_files: bool,
    },
    Recheck(Vec<String>),
    SetCategory {
        hashes: Vec<String>,
        category: String,
    },
    AddTags {
        hashes: Vec<String>,
        tags: BTreeSet<String>,
    },
    RemoveTags {
        hashes: Vec<String>,
        tags: BTreeSet<String>,
    },
    Relocate {
        hashes: Vec<String>,
        to: PathBuf,
    },
    /// The files to download; the others are skipped.
    SetOnlyFiles {
        hash: String,
        files: Vec<usize>,
    },
    /// Renames a category and the ones below it.
    RenameCategory {
        from: String,
        to: String,
    },
}

#[derive(Debug)]
pub enum Command {
    SetVisible(bool),
    Run(Op),
    Add(AddRequest),
    /// Reads a torrent's name and files; a magnet fetches them first.
    Inspect(AddSource),
    CancelInspect,
    /// The torrent the detail pane shows; `None` when it is closed.
    Detail(Option<String>),
    SaveConfig(Config),
    /// Keeps the API password in the keyring; empty removes it.
    SetApiPassword(String),
    /// Creates the category or changes its folder.
    SaveCategory {
        name: String,
        folder: Option<PathBuf>,
    },
    RemoveCategory(String),
    /// Imports a qBittorrent `BT_backup` folder.
    Import(PathBuf),
    PickFolder(FolderPurpose),
    PickTorrentFile,
    /// Reads a `.torrent` the user dropped or another process handed over.
    LoadTorrent(PathBuf),
    OpenFolder(PathBuf),
    /// Asks how much room the disk of a folder has.
    FreeSpace(PathBuf),
    SaveGui(GuiState),
    ReloadThemes,
    Shutdown,
}

#[derive(Debug)]
pub enum Event {
    /// The engine could not start: the reason, in words, and the
    /// configuration that was loaded, so Settings can fix it.
    EngineFailed {
        reason: String,
        config: Config,
    },
    /// The engine is running with this configuration.
    Running(Config),
    Snapshot(Arc<Snapshot>),
    Detail(Arc<DetailData>),
    Inspected(Result<Inspected, String>),
    /// `None` when the chooser was cancelled.
    FolderPicked {
        purpose: FolderPurpose,
        path: Option<PathBuf>,
    },
    /// Bytes left on the disk of `path`; `None` when it cannot be asked.
    FreeSpace {
        path: PathBuf,
        free: Option<u64>,
    },
    /// A `.torrent` file's name and bytes.
    TorrentLoaded {
        name: String,
        bytes: Vec<u8>,
    },
    Added(String),
    /// The torrent being added is already in the list.
    Exists(String),
    /// Whether the keyring holds a password for the API.
    ApiPassword(bool),
    Imported(Result<Arc<ImportReport>, String>),
    /// The qBittorrent profile found on this machine, if any.
    ImportSource(Option<Source>),
    Alert(Alert),
    /// Something worth knowing that is not a failure.
    Notice(String),
    Failed(String),
    SystemDark(bool),
    Themes(Themes),
    /// A signal asked the process to end; the window should quit.
    Terminate,
}

/// How often the window gets a fresh snapshot.
#[must_use]
pub fn poll_interval(window_visible: bool) -> Duration {
    if window_visible {
        SNAPSHOT_VISIBLE
    } else {
        SNAPSHOT_HIDDEN
    }
}

#[derive(Clone)]
struct Emitter {
    events: mpsc::Sender<Event>,
    waker: Waker,
}

impl Emitter {
    fn send(&self, event: Event) {
        if self.events.send(event).is_ok() {
            self.waker.wake();
        }
    }

    fn fail(&self, err: &EngineError) {
        self.send(Event::Failed(err.to_string()));
    }
}

#[derive(Debug)]
pub struct Backend {
    commands: UnboundedSender<Command>,
    events: mpsc::Receiver<Event>,
    thread: Option<std::thread::JoinHandle<()>>,
    /// A command found the thread gone; [`Backend::events`] reports it once.
    stopped: AtomicBool,
}

impl Backend {
    /// Starts the thread, which starts the engine right away.
    ///
    /// # Errors
    /// The thread cannot be created.
    pub fn spawn(paths: Paths, waker: Waker, secrets: Box<dyn Secrets>) -> std::io::Result<Self> {
        let (commands, receiver) = unbounded_channel();
        let (events_tx, events) = mpsc::channel();
        let emitter = Emitter {
            events: events_tx,
            waker,
        };
        let thread = std::thread::Builder::new()
            .name("seedfast-backend".into())
            .spawn(move || {
                let runtime = match tokio::runtime::Builder::new_multi_thread()
                    .worker_threads(4)
                    .enable_all()
                    .build()
                {
                    Ok(runtime) => runtime,
                    Err(err) => {
                        log::error!("cannot start the backend runtime: {err}");
                        return;
                    }
                };
                runtime.block_on(run(paths, secrets, emitter, receiver));
                runtime.shutdown_timeout(SHUTDOWN_GRACE);
            })?;
        Ok(Self {
            commands,
            events,
            thread: Some(thread),
            stopped: AtomicBool::new(false),
        })
    }

    pub fn send(&self, command: Command) {
        if self.commands.send(command).is_err() {
            log::warn!("the backend is not running");
            self.stopped.store(true, Ordering::Relaxed);
        }
    }

    /// What arrived since the last call, oldest first. A command sent to a
    /// thread that is gone ends the list with [`Event::Failed`].
    #[must_use]
    pub fn events(&self) -> Vec<Event> {
        let mut events: Vec<Event> = self.events.try_iter().collect();
        if self.stopped.swap(false, Ordering::Relaxed) {
            events.push(Event::Failed(WORKER_STOPPED.to_owned()));
        }
        events
    }

    /// Finishes what was already sent (a last save of the window's state
    /// among it), stops the engine and the thread.
    pub fn shutdown(&mut self) {
        let _ = self.commands.send(Command::Shutdown);
        if let Some(thread) = self.thread.take()
            && thread.join().is_err()
        {
            log::error!("the backend thread panicked");
        }
    }
}

impl Drop for Backend {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// Runs `work` on the blocking pool. `None` when it panicked.
async fn blocking<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    match tokio::task::spawn_blocking(work).await {
        Ok(value) => Some(value),
        Err(err) => {
            log::error!("a background call failed: {err}");
            None
        }
    }
}

/// Runs `work` on a thread of its own, outside the runtime: the keyring
/// runs a runtime of its own, which tokio refuses inside another.
async fn outside_runtime<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
) -> Option<T> {
    let (sender, receiver) = tokio::sync::oneshot::channel();
    let spawned = std::thread::Builder::new()
        .name("seedfast-keyring".into())
        .spawn(move || {
            let _ = sender.send(work());
        });
    if let Err(err) = spawned {
        log::error!("cannot start a keyring thread: {err}");
        return None;
    }
    receiver.await.ok()
}

fn stall_after(config: &Config) -> Duration {
    Duration::from_secs(u64::from(config.notifications.stall_minutes) * 60)
}

struct Worker {
    paths: Arc<Paths>,
    emitter: Emitter,
    visible: bool,
    config: Config,
    engine: Option<Engine>,
    ticker: Ticker,
    watch: Watch,
    detail: Option<String>,
    inspect: Option<AbortHandle>,
    control: Option<tokio::task::JoinHandle<()>>,
    api: Option<tokio::task::JoinHandle<()>>,
    secrets: Arc<dyn Secrets>,
    last_snapshot: Option<Instant>,
    /// When the download folder's disk was last asked, and its answer.
    free_space: Option<(Instant, Option<u64>)>,
    /// What the control socket hands requests to.
    host: HostSender<HostRequest>,
}

impl Worker {
    fn new(
        paths: Paths,
        secrets: Box<dyn Secrets>,
        emitter: Emitter,
        host: HostSender<HostRequest>,
    ) -> Self {
        Self {
            host,
            paths: Arc::new(paths),
            emitter,
            visible: true,
            config: Config::default(),
            engine: None,
            ticker: Ticker::default(),
            watch: Watch::new(Duration::MAX),
            detail: None,
            inspect: None,
            control: None,
            api: None,
            secrets: Arc::from(secrets),
            last_snapshot: None,
            free_space: None,
        }
    }

    async fn start_engine(&mut self) {
        let (config, started) = match Config::load(&self.paths) {
            Ok(config) => {
                let started = Engine::start(&self.paths, &config)
                    .await
                    .map_err(|err| err.to_string());
                (config, started)
            }
            Err(err) => (Config::default(), Err(err.to_string())),
        };
        match started {
            Ok(engine) => {
                self.watch = Watch::new(stall_after(&config));
                self.ticker = Ticker::default();
                self.control = Some(serve_control(
                    engine.clone(),
                    self.paths.control_socket(),
                    self.host.clone(),
                ));
                self.engine = Some(engine);
                self.last_snapshot = None;
                self.free_space = None;
                self.emitter.send(Event::Running(config.clone()));
                self.find_import_source();
            }
            Err(reason) => self.emitter.send(Event::EngineFailed {
                reason,
                config: config.clone(),
            }),
        }
        self.config = config;
        self.restart_api().await;
    }

    async fn api_password(&self) -> Option<String> {
        let secrets = Arc::clone(&self.secrets);
        match outside_runtime(move || secrets.get(API_SECRET)).await {
            Some(Ok(password)) => password,
            Some(Err(err)) => {
                log::warn!("cannot read the API password: {err}");
                None
            }
            None => None,
        }
    }

    /// Stops the API server and starts it again when it is on.
    async fn restart_api(&mut self) {
        if let Some(api) = self.api.take() {
            api.abort();
            let _ = api.await;
        }
        let password = self.api_password().await;
        self.emitter.send(Event::ApiPassword(password.is_some()));
        let Some(engine) = self.engine.clone() else {
            return;
        };
        if !self.config.api.enabled {
            return;
        }
        let config = self.config.api.clone();
        let emitter = self.emitter.clone();
        self.api = Some(tokio::spawn(async move {
            if let Err(err) =
                seedfast_api::serve(engine, config, password, std::future::pending()).await
            {
                emitter.send(Event::Failed(format!(
                    "Radarr and Sonarr cannot connect: {err}"
                )));
            }
        }));
    }

    /// Keeps the password in the keyring (empty removes it) and restarts
    /// the API. The error is the text to show.
    async fn set_api_password(&mut self, password: String) -> Result<(), String> {
        let secrets = Arc::clone(&self.secrets);
        let url = format!("http://{}:{}", self.config.api.bind, self.config.api.port);
        let saved = outside_runtime(move || {
            if password.is_empty() {
                secrets.delete(API_SECRET)
            } else {
                secrets.put(API_SECRET, &url, &password)
            }
        })
        .await;
        self.restart_api().await;
        match saved {
            Some(Ok(())) => Ok(()),
            Some(Err(err)) => Err(format!("Cannot keep the password: {err}")),
            None => Err("Cannot keep the password: the keyring did not answer.".to_owned()),
        }
    }

    /// Runs what the control socket asked for and answers it.
    async fn host(&mut self, request: HostRequest) {
        match request {
            HostRequest::SetApiPassword { password, reply } => {
                let result = if password.0.is_empty() {
                    Err("The password is empty.".to_owned())
                } else {
                    self.set_api_password(password.0).await
                };
                let _ = reply.send(result);
            }
            HostRequest::ApplyConfig { toml, reply } => {
                let _ = reply.send(self.apply_config(&toml).await);
            }
        }
    }

    async fn apply_config(&mut self, toml: &str) -> Result<(), HostError> {
        let config = self.config.merged(toml).map_err(|err| match err {
            ConfigError::Parse(_) | ConfigError::UnknownKeys(_) => {
                HostError::BadRequest(err.to_string())
            }
            ConfigError::Io { .. } => HostError::Failed(err.to_string()),
        })?;
        self.save_config(config).await.map_err(HostError::Failed)
    }

    fn save_category(&self, name: &str, folder: Option<PathBuf>) {
        let Some(engine) = self.engine() else {
            return;
        };
        let known = engine
            .categories_with_folders()
            .iter()
            .any(|(category, _)| category == name);
        let saved = if known {
            engine.edit_category(name, folder)
        } else {
            engine.create_category(name, folder)
        };
        if let Err(err) = saved {
            self.emitter.fail(&err);
        }
    }

    fn remove_category(&self, name: String) {
        let Some(engine) = self.engine() else {
            return;
        };
        if let Err(err) = engine.remove_categories(&[name]) {
            self.emitter.fail(&err);
        }
    }

    /// Asks the disk at most every `FREE_SPACE_EVERY`: the snapshot is built
    /// every second and the answer barely moves.
    async fn free_space(&mut self, dir: &Path) -> Option<u64> {
        if let Some((asked, free)) = self.free_space
            && asked.elapsed() < FREE_SPACE_EVERY
        {
            return free;
        }
        let dir = dir.to_owned();
        let free = blocking(move || disk::free_space(&dir)).await.flatten();
        self.free_space = Some((Instant::now(), free));
        free
    }

    fn find_import_source(&self) {
        let emitter = self.emitter.clone();
        let home = self.paths.home.clone();
        tokio::spawn(async move {
            let source = blocking(move || import::detect(&home)).await.flatten();
            emitter.send(Event::ImportSource(source));
        });
    }

    /// Always ends in `Event::Imported`: the window shows the import as
    /// running until it comes.
    fn import(&self, folder: PathBuf) {
        let emitter = self.emitter.clone();
        let Some(engine) = self.engine.clone() else {
            emitter.send(Event::Imported(Err(NOT_RUNNING.to_owned())));
            return;
        };
        let home = self.paths.home.clone();
        tokio::spawn(async move {
            let read = blocking(move || {
                let categories = Source::at(&folder)
                    .and_then(|source| source.categories_file)
                    .map(|file| import::read_categories(&file))
                    .transpose();
                (import::scan(&folder), categories)
            })
            .await;
            let result = match read {
                Some((Ok(items), categories)) => {
                    let categories = categories.unwrap_or_else(|err| {
                        emitter.send(Event::Notice(err.to_string()));
                        None
                    });
                    let report = engine.import(items, categories.unwrap_or_default()).await;
                    Ok(Arc::new(report))
                }
                Some((Err(err), _)) => Err(err.to_string()),
                None => Err("The import stopped unexpectedly.".to_owned()),
            };
            emitter.send(Event::Imported(result));
            let source = blocking(move || import::detect(&home)).await.flatten();
            emitter.send(Event::ImportSource(source));
        });
    }

    async fn stop_engine(&mut self) {
        if let Some(inspect) = self.inspect.take() {
            inspect.abort();
        }
        if let Some(api) = self.api.take() {
            api.abort();
            let _ = api.await;
        }
        if let Some(control) = self.control.take() {
            control.abort();
            let _ = control.await;
            let _ = std::fs::remove_file(self.paths.control_socket());
        }
        if let Some(engine) = self.engine.take()
            && let Err(err) = engine.stop().await
        {
            log::warn!("stopping the engine: {err}");
        }
    }

    /// The engine, or a failure event when it is not running.
    fn engine(&self) -> Option<Engine> {
        if self.engine.is_none() {
            self.emitter.send(Event::Failed(NOT_RUNNING.to_owned()));
        }
        self.engine.clone()
    }

    async fn tick(&mut self) {
        let Some(engine) = self.engine.clone() else {
            return;
        };
        let now = Timestamp::now();
        if let Err(err) = self.ticker.tick(&engine, now, &self.config.goals).await {
            log::warn!("seeding bookkeeping: {err}");
        }
        let current = engine.snapshot();
        for alert in self.watch.observe(now, &current.torrents) {
            self.emitter.send(Event::Alert(alert));
        }
        let due = self
            .last_snapshot
            .is_none_or(|last| last.elapsed() >= poll_interval(self.visible));
        if !due {
            return;
        }
        self.last_snapshot = Some(Instant::now());
        let folders = engine.categories_with_folders();
        let mut snapshot = Snapshot::of(
            current.torrents,
            folders.iter().map(|(name, _)| name.as_str()),
            current.server,
        );
        snapshot.tags = current.tags;
        snapshot.category_folders = folders;
        snapshot.default_dir = engine.default_dir().to_path_buf();
        snapshot.free_space = self.free_space(&snapshot.default_dir).await;
        self.emitter.send(Event::Snapshot(Arc::new(snapshot)));
        if let Some(hash) = detail_target(self.visible, self.detail.as_deref()) {
            self.emitter
                .send(Event::Detail(Arc::new(DetailData::of(&engine, hash))));
        }
    }

    fn run_op(&self, op: Op) {
        let Some(engine) = self.engine() else {
            return;
        };
        let emitter = self.emitter.clone();
        tokio::spawn(async move {
            if let Err(err) = apply(&engine, op, &emitter).await {
                emitter.fail(&err);
            }
        });
    }

    fn add(&self, request: AddRequest) {
        let Some(engine) = self.engine() else {
            return;
        };
        let emitter = self.emitter.clone();
        tokio::spawn(async move {
            match engine.add(request).await {
                Ok(hash) => emitter.send(Event::Added(hash)),
                Err(EngineError::Exists(hash)) => emitter.send(Event::Exists(hash)),
                Err(err) => emitter.fail(&err),
            }
        });
    }

    fn inspect(&mut self, source: AddSource) {
        self.cancel_inspect();
        let Some(engine) = self.engine() else {
            return;
        };
        let emitter = self.emitter.clone();
        let task = tokio::spawn(async move {
            let result = engine.inspect(source).await.map_err(|err| err.to_string());
            emitter.send(Event::Inspected(result));
        });
        self.inspect = Some(task.abort_handle());
    }

    fn cancel_inspect(&mut self) {
        if let Some(inspect) = self.inspect.take() {
            inspect.abort();
        }
    }

    fn show_detail(&mut self, hash: Option<String>) {
        self.detail = hash;
        if let (Some(engine), Some(hash)) = (
            &self.engine,
            detail_target(self.visible, self.detail.as_deref()),
        ) {
            self.emitter
                .send(Event::Detail(Arc::new(DetailData::of(engine, hash))));
        }
    }

    /// Writes the settings and puts them to use. The error is the text to
    /// show; nothing changed then.
    async fn save_config(&mut self, config: Config) -> Result<(), String> {
        let path_owner = Arc::clone(&self.paths);
        let saved = config.clone();
        match blocking(move || saved.save(&path_owner)).await {
            Some(Ok(())) => {}
            Some(Err(err)) => return Err(err.to_string()),
            None => return Err("Saving the settings stopped unexpectedly.".to_owned()),
        }
        let restart = self.engine.is_none() || config.engine != self.config.engine;
        if restart {
            self.stop_engine().await;
            self.start_engine().await;
            return Ok(());
        }
        if let Some(engine) = &self.engine {
            engine.set_limits(&config.limits);
            if config.adding != self.config.adding {
                engine.set_adding(&config.adding);
            }
        }
        if config.notifications != self.config.notifications {
            self.watch = Watch::new(stall_after(&config));
        }
        let api_changed = config.api != self.config.api;
        self.config = config;
        if api_changed {
            self.restart_api().await;
        }
        self.emitter.send(Event::Running(self.config.clone()));
        Ok(())
    }

    fn save_gui(&self, state: &GuiState) {
        let path = gui_state::file(&self.paths);
        let json = match state.to_json() {
            Ok(json) => json,
            Err(err) => {
                log::warn!("cannot encode the window state: {err}");
                return;
            }
        };
        tokio::spawn(async move {
            if let Some(Err(err)) = blocking(move || fastframe_file::write(&path, json)).await {
                log::warn!("cannot save the window state: {err}");
            }
        });
    }

    fn reload_themes(&self) {
        let dir = self.paths.themes_dir();
        let emitter = self.emitter.clone();
        tokio::spawn(async move {
            if let Some(themes) = blocking(move || Themes::load(&dir)).await {
                emitter.send(Event::Themes(themes));
            }
        });
    }
}

/// The torrent whose detail is worth computing: only one the open pane
/// shows, and only while the window is visible.
fn detail_target(window_visible: bool, shown: Option<&str>) -> Option<&str> {
    shown.filter(|_| window_visible)
}

/// The signals that ask the process to end.
struct Terminate {
    signals: Vec<Signal>,
}

impl Terminate {
    fn install() -> Self {
        let signals = [
            SignalKind::terminate(),
            SignalKind::interrupt(),
            SignalKind::hangup(),
        ]
        .into_iter()
        .filter_map(|kind| match signal(kind) {
            Ok(signal) => Some(signal),
            Err(err) => {
                log::warn!("cannot watch a termination signal: {err}");
                None
            }
        })
        .collect();
        Self { signals }
    }

    /// Resolves each time one of the signals arrives.
    async fn requested(&mut self) {
        if self.signals.is_empty() {
            std::future::pending::<()>().await;
        }
        select_all(
            self.signals
                .iter_mut()
                .map(|signal| Box::pin(signal.recv())),
        )
        .await;
    }
}

/// The socket the CLI talks to, until the engine stops.
fn serve_control(
    engine: Engine,
    socket: PathBuf,
    host: HostSender<HostRequest>,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        if let Err(err) =
            seedfast_core::control::serve(engine, &socket, Some(host), std::future::pending()).await
        {
            log::warn!("the command line cannot reach seedfast: {err}");
        }
    })
}

fn pick_folder(purpose: FolderPurpose, emitter: Emitter) {
    tokio::spawn(async move {
        let path = rfd::AsyncFileDialog::new()
            .set_title("Choose Folder")
            .pick_folder()
            .await
            .map(|handle| handle.path().to_path_buf());
        emitter.send(Event::FolderPicked { purpose, path });
    });
}

fn free_space_of(path: PathBuf, emitter: Emitter) {
    tokio::spawn(async move {
        let asked = blocking(move || {
            let free = disk::free_space(&path);
            (path, free)
        });
        if let Some((path, free)) = asked.await {
            emitter.send(Event::FreeSpace { path, free });
        }
    });
}

fn pick_torrent_file(emitter: Emitter) {
    tokio::spawn(async move {
        let picked = rfd::AsyncFileDialog::new()
            .set_title("Choose Torrent File")
            .add_filter("Torrent files", &["torrent"])
            .pick_file()
            .await;
        if let Some(handle) = picked {
            load_torrent(handle.path().to_path_buf(), &emitter).await;
        }
    });
}

async fn load_torrent(path: PathBuf, emitter: &Emitter) {
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let read = async {
        let size = tokio::fs::metadata(&path).await?.len();
        if size > TORRENT_FILE_LIMIT {
            return Err(std::io::Error::other("too large for a torrent file"));
        }
        tokio::fs::read(&path).await
    };
    match read.await {
        Ok(bytes) => emitter.send(Event::TorrentLoaded { name, bytes }),
        Err(err) => emitter.send(Event::Failed(format!("{}: {err}", path.display()))),
    }
}

fn open_folder(path: PathBuf, emitter: Emitter) {
    tokio::spawn(async move {
        if !tokio::fs::metadata(&path)
            .await
            .is_ok_and(|meta| meta.is_dir())
        {
            emitter.send(Event::Failed(format!("{} does not exist.", path.display())));
            return;
        }
        let status = tokio::process::Command::new(OPENER)
            .arg(&path)
            .status()
            .await;
        if !status.is_ok_and(|status| status.success()) {
            emitter.send(Event::Failed(format!("Cannot open {}.", path.display())));
        }
    });
}

/// Every torrent when `hashes` is empty.
fn targets(engine: &Engine, hashes: Vec<String>) -> Vec<String> {
    if hashes.is_empty() {
        engine
            .snapshot()
            .torrents
            .into_iter()
            .map(|torrent| torrent.hash)
            .collect()
    } else {
        hashes
    }
}

async fn apply(engine: &Engine, op: Op, emitter: &Emitter) -> Result<(), EngineError> {
    match op {
        Op::Start(hashes) => engine.start_torrents(&targets(engine, hashes)).await,
        Op::Stop(hashes) => engine.stop_torrents(&targets(engine, hashes)).await,
        Op::Delete { hashes, with_files } => {
            if let Some(warning) = engine.delete(&hashes, with_files).await? {
                emitter.send(Event::Notice(warning));
            }
            Ok(())
        }
        Op::Recheck(hashes) => {
            for hash in hashes {
                engine.recheck(&hash).await?;
            }
            Ok(())
        }
        Op::SetCategory { hashes, category } => engine.set_category(&hashes, &category),
        Op::AddTags { hashes, tags } => engine.add_tags(&hashes, &tags),
        Op::RemoveTags { hashes, tags } => engine.remove_tags(&hashes, &tags),
        Op::Relocate { hashes, to } => {
            for hash in hashes {
                engine.relocate(&hash, to.clone()).await?;
            }
            Ok(())
        }
        Op::SetOnlyFiles { hash, files } => engine.set_only_files(&hash, &files).await,
        Op::RenameCategory { from, to } => engine.rename_category(&from, &to),
    }
}

fn follow_appearance(emitter: Emitter) {
    tokio::spawn(async move {
        let publish = |dark| emitter.send(Event::SystemDark(dark));
        if let Err(err) = crate::appearance::follow(publish).await {
            log::debug!("the desktop's colour scheme is unavailable: {err}");
        }
    });
}

async fn run(
    paths: Paths,
    secrets: Box<dyn Secrets>,
    emitter: Emitter,
    mut commands: UnboundedReceiver<Command>,
) {
    follow_appearance(emitter.clone());
    let mut terminate = Terminate::install();
    let (host, mut host_requests): (_, HostReceiver<HostRequest>) =
        tokio::sync::mpsc::channel(HOST_QUEUE);
    let mut worker = Worker::new(paths, secrets, emitter, host);
    worker.start_engine().await;
    let mut tick = tokio::time::interval(TICK);
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        tokio::select! {
            command = commands.recv() => {
                let Some(command) = command else { break };
                match command {
                    Command::Shutdown => break,
                    Command::SetVisible(visible) => {
                        worker.visible = visible;
                        if visible {
                            worker.last_snapshot = None;
                        }
                    }
                    Command::Run(op) => worker.run_op(op),
                    Command::Add(request) => worker.add(request),
                    Command::Inspect(source) => worker.inspect(source),
                    Command::CancelInspect => worker.cancel_inspect(),
                    Command::Detail(hash) => worker.show_detail(hash),
                    Command::SaveConfig(config) => {
                        if let Err(reason) = worker.save_config(config).await {
                            worker.emitter.send(Event::Failed(reason));
                        }
                    }
                    Command::SetApiPassword(password) => {
                        if let Err(reason) = worker.set_api_password(password).await {
                            worker.emitter.send(Event::Failed(reason));
                        }
                    }
                    Command::SaveCategory { name, folder } => worker.save_category(&name, folder),
                    Command::RemoveCategory(name) => worker.remove_category(name),
                    Command::Import(folder) => worker.import(folder),
                    Command::PickFolder(purpose) => pick_folder(purpose, worker.emitter.clone()),
                    Command::PickTorrentFile => pick_torrent_file(worker.emitter.clone()),
                    Command::LoadTorrent(path) => {
                        let emitter = worker.emitter.clone();
                        tokio::spawn(async move { load_torrent(path, &emitter).await });
                    }
                    Command::OpenFolder(path) => open_folder(path, worker.emitter.clone()),
                    Command::FreeSpace(path) => free_space_of(path, worker.emitter.clone()),
                    Command::SaveGui(state) => worker.save_gui(&state),
                    Command::ReloadThemes => worker.reload_themes(),
                }
            }
            Some(request) = host_requests.recv() => worker.host(request).await,
            () = terminate.requested() => worker.emitter.send(Event::Terminate),
            _ = tick.tick() => worker.tick().await,
        }
    }
    worker.stop_engine().await;
}

#[cfg(test)]
mod tests {
    use std::net::TcpListener;
    use std::path::Path;

    use seedfast_core::control::Hidden;
    use seedfast_core::secret::Memory;

    use super::*;

    fn worker(root: &Path) -> (Worker, mpsc::Receiver<Event>) {
        let (events, receiver) = mpsc::channel();
        let emitter = Emitter {
            events,
            waker: Waker::default(),
        };
        let (host, _) = tokio::sync::mpsc::channel(HOST_QUEUE);
        let worker = Worker::new(
            Paths::under(root),
            Box::new(Memory::default()),
            emitter,
            host,
        );
        (worker, receiver)
    }

    fn offline_config(port: u16) -> Config {
        let mut config = Config::default();
        config.engine.listen_port = port;
        config.engine.dht = false;
        config.engine.upnp = false;
        config.engine.lsd = false;
        config
    }

    /// Asked on the wildcard address, where the engine listens: a port can
    /// be free on loopback while a connection of another program holds it.
    fn free_port() -> u16 {
        TcpListener::bind("[::]:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port()
    }

    #[test]
    fn poll_is_slower_while_hidden() {
        assert_eq!(poll_interval(true), Duration::from_secs(1));
        assert_eq!(poll_interval(false), Duration::from_secs(5));
    }

    #[test]
    fn detail_is_computed_only_for_an_open_pane_in_a_visible_window() {
        assert_eq!(detail_target(true, Some("abc")), Some("abc"));
        assert_eq!(detail_target(false, Some("abc")), None);
        assert_eq!(detail_target(true, None), None);
    }

    /// A qBittorrent profile under the worker's home, holding one torrent.
    fn qbittorrent(root: &Path, categories: Option<&str>) -> PathBuf {
        let home = Paths::under(root).home;
        let backup = home.join(".local/share/qBittorrent/BT_backup");
        std::fs::create_dir_all(&backup).unwrap();
        std::fs::write(
            backup.join(format!("{}.fastresume", "ab".repeat(20))),
            b"de",
        )
        .unwrap();
        if let Some(json) = categories {
            let config = home.join(".config/qBittorrent");
            std::fs::create_dir_all(&config).unwrap();
            std::fs::write(config.join("categories.json"), json).unwrap();
        }
        backup
    }

    /// Everything that arrives up to the first event `last` accepts.
    async fn events_until(
        events: &mpsc::Receiver<Event>,
        last: impl Fn(&Event) -> bool,
    ) -> Vec<Event> {
        let mut seen = Vec::new();
        for _ in 0..400 {
            for event in events.try_iter() {
                let done = last(&event);
                seen.push(event);
                if done {
                    return seen;
                }
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        panic!("the event never came: {seen:?}");
    }

    fn report_of(events: &[Event]) -> Arc<ImportReport> {
        match events.last() {
            Some(Event::Imported(Ok(report))) => report.clone(),
            _ => panic!("expected a finished import, got {events:?}"),
        }
    }

    async fn started(root: &Path) -> (Worker, mpsc::Receiver<Event>) {
        offline_config(free_port())
            .save(&Paths::under(root))
            .unwrap();
        let (mut worker, events) = worker(root);
        worker.start_engine().await;
        assert!(
            worker.engine.is_some(),
            "the engine did not start: {:?}",
            events.try_iter().collect::<Vec<_>>()
        );
        (worker, events)
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn the_engine_start_reports_the_qbittorrent_it_finds() {
        let dir = tempfile::tempdir().unwrap();
        let backup = qbittorrent(dir.path(), None);

        let (mut worker, events) = started(dir.path()).await;

        let seen = events_until(&events, |event| matches!(event, Event::ImportSource(_))).await;
        let Some(Event::ImportSource(Some(source))) = seen.last() else {
            panic!("expected a source, got {seen:?}");
        };
        assert_eq!(source.bt_backup, backup);
        assert_eq!(source.torrents, 1);
        worker.stop_engine().await;
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn an_import_brings_the_categories_kept_beside_the_folder() {
        let dir = tempfile::tempdir().unwrap();
        let json =
            r#"{"Games": {"save_path": ""}, "Games/Switch": {"save_path": "/games/switch"}}"#;
        let backup = qbittorrent(dir.path(), Some(json));
        let (mut worker, events) = started(dir.path()).await;

        worker.import(backup);

        let seen = events_until(&events, |event| matches!(event, Event::Imported(_))).await;
        let report = report_of(&seen);
        assert_eq!(report.added, ["ab".repeat(20)]);
        assert_eq!(report.categories_added, 2);
        assert_eq!(
            worker.engine.as_ref().unwrap().categories_with_folders(),
            [
                ("Games".to_owned(), None),
                ("Games/Switch".to_owned(), Some("/games/switch".into())),
            ]
        );
        worker.stop_engine().await;
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_damaged_categories_file_is_named_and_the_torrents_still_come() {
        let dir = tempfile::tempdir().unwrap();
        let backup = qbittorrent(dir.path(), Some("[1, 2"));
        let (mut worker, events) = started(dir.path()).await;

        worker.import(backup);

        let seen = events_until(&events, |event| matches!(event, Event::Imported(_))).await;
        assert_eq!(report_of(&seen).added, ["ab".repeat(20)]);
        assert!(
            seen.iter().any(
                |event| matches!(event, Event::Notice(text) if text.contains("categories.json"))
            ),
            "{seen:?}"
        );
        worker.stop_engine().await;
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn the_snapshot_says_how_much_room_the_download_folder_has() {
        let dir = tempfile::tempdir().unwrap();
        let (mut worker, events) = started(dir.path()).await;

        worker.tick().await;

        let free = events.try_iter().find_map(|event| match event {
            Event::Snapshot(snapshot) => Some(snapshot.free_space),
            _ => None,
        });
        assert!(free.flatten().is_some_and(|free| free > 0), "{free:?}");
        worker.stop_engine().await;
    }

    #[tokio::test]
    async fn an_import_without_an_engine_ends_as_failed() {
        let dir = tempfile::tempdir().unwrap();
        let (worker, events) = worker(dir.path());

        worker.import(dir.path().to_owned());

        assert!(
            events
                .try_iter()
                .any(|event| matches!(event, Event::Imported(Err(_))))
        );
    }

    #[tokio::test]
    async fn a_failed_start_still_hands_over_the_config_and_saving_restarts() {
        let dir = tempfile::tempdir().unwrap();
        let busy = TcpListener::bind("0.0.0.0:0").unwrap();
        let taken = busy.local_addr().unwrap().port();
        let stuck = offline_config(taken);
        stuck.save(&Paths::under(dir.path())).unwrap();
        let (mut worker, events) = worker(dir.path());

        worker.start_engine().await;

        let failed: Vec<_> = events
            .try_iter()
            .filter_map(|event| match event {
                Event::EngineFailed { config, .. } => Some(config),
                _ => None,
            })
            .collect();
        assert_eq!(failed, [stuck]);
        assert!(worker.engine.is_none());

        let fixed = offline_config(free_port());
        worker.save_config(fixed.clone()).await.unwrap();

        let running: Vec<_> = events
            .try_iter()
            .filter_map(|event| match event {
                Event::Running(config) => Some(config),
                _ => None,
            })
            .collect();
        assert_eq!(running, [fixed]);
        assert!(worker.engine.is_some());
        worker.stop_engine().await;
    }

    async fn login(port: u16, password: &str) -> String {
        use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

        let body = format!("username=admin&password={password}");
        let request = format!(
            "POST /api/v2/auth/login HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\
             Content-Type: application/x-www-form-urlencoded\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        );
        for _ in 0..100 {
            let Ok(mut stream) = tokio::net::TcpStream::connect(("127.0.0.1", port)).await else {
                tokio::time::sleep(Duration::from_millis(50)).await;
                continue;
            };
            stream.write_all(request.as_bytes()).await.unwrap();
            let mut answer = String::new();
            stream.read_to_string(&mut answer).await.unwrap();
            return answer;
        }
        panic!("the API never listened on {port}");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn the_socket_sets_the_password_and_the_api_starts() {
        let dir = tempfile::tempdir().unwrap();
        let mut config = offline_config(free_port());
        config.api.enabled = true;
        config.api.port = free_port();
        config.save(&Paths::under(dir.path())).unwrap();
        let (mut worker, events) = worker(dir.path());
        worker.start_engine().await;
        let (reply, answer) = tokio::sync::oneshot::channel();

        worker
            .host(HostRequest::SetApiPassword {
                password: Hidden("hunter2".into()),
                reply,
            })
            .await;

        assert_eq!(answer.await.unwrap(), Ok(()));
        assert!(login(config.api.port, "hunter2").await.ends_with("Ok."));
        assert!(
            events
                .try_iter()
                .any(|event| matches!(event, Event::ApiPassword(true)))
        );
        worker.stop_engine().await;
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn applying_adding_settings_keeps_the_engine_running() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::under(dir.path());
        let (mut worker, events) = started(dir.path()).await;
        let hash = "a".repeat(40);
        let engine = worker.engine.clone().unwrap();
        engine
            .add(AddRequest::new(AddSource::Magnet(format!(
                "magnet:?xt=urn:btih:{hash}"
            ))))
            .await
            .unwrap();
        events.try_iter().for_each(drop);

        let applied = worker
            .apply_config("[adding]\nskip_patterns = [\"*.scr\"]\n")
            .await;

        assert_eq!(applied, Ok(()));
        let running: Vec<Config> = events
            .try_iter()
            .filter_map(|event| match event {
                Event::Running(config) => Some(config),
                _ => None,
            })
            .collect();
        assert_eq!(running.len(), 1);
        assert_eq!(running[0].adding.skip_patterns, ["*.scr"]);
        assert!(engine.lookup(&hash), "the engine restarted");
        assert_eq!(
            Config::load(&paths).unwrap().adding.skip_patterns,
            ["*.scr"]
        );
        worker.stop_engine().await;
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn applying_an_unknown_key_changes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::under(dir.path());
        offline_config(free_port()).save(&paths).unwrap();
        let (mut worker, _events) = worker(dir.path());
        worker.start_engine().await;

        let applied = worker
            .apply_config("[api]\nenabled = true\n[nope]\nx = 1\n")
            .await;

        assert_eq!(
            applied,
            Err(HostError::BadRequest("Unknown settings: nope".into()))
        );
        assert!(!Config::load(&paths).unwrap().api.enabled);
        assert!(!worker.config.api.enabled);
        worker.stop_engine().await;
    }

    #[tokio::test]
    async fn a_damaged_config_fails_the_start_with_defaults_to_edit() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::under(dir.path());
        std::fs::create_dir_all(paths.config_file().parent().unwrap()).unwrap();
        std::fs::write(paths.config_file(), "engine = [").unwrap();
        let (mut worker, events) = worker(dir.path());

        worker.start_engine().await;

        let failed: Vec<_> = events
            .try_iter()
            .filter_map(|event| match event {
                Event::EngineFailed { config, .. } => Some(config),
                _ => None,
            })
            .collect();
        assert_eq!(failed, [Config::default()]);
    }

    #[tokio::test]
    async fn termination_signals_are_noticed_instead_of_killing_the_process() {
        let mut terminate = Terminate::install();

        for name in ["TERM", "INT", "HUP"] {
            let status = std::process::Command::new("sh")
                .args(["-c", &format!("kill -{name} {}", std::process::id())])
                .status()
                .unwrap();
            assert!(status.success());

            tokio::time::timeout(Duration::from_secs(5), terminate.requested())
                .await
                .unwrap();
        }
    }
}
