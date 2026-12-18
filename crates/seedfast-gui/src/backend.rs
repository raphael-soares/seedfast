//! The thread that talks to the engine. It owns the session and the synced
//! model, polls `sync/maindata`, runs what the window asks and reports back
//! as [`Event`]s. Every Web API call is blocking, so each one runs on
//! tokio's blocking pool.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::time::Duration;

use fastframe_shell::Waker;
use jiff::Timestamp;
use seedfast_core::actions::{self, Priority};
use seedfast_core::alerts::{Alert, Watch};
use seedfast_core::api::{ApiError, Session};
use seedfast_core::config::{self, Config, ConfigError};
use seedfast_core::endpoint::Endpoint;
use seedfast_core::model::{self, Model};
use seedfast_core::paths::Paths;
use seedfast_core::secret::{Secrets, secrets_from_env};
use tokio::sync::Notify;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

use crate::gui_state::{self, GuiState};
use crate::snapshot::Snapshot;
use crate::theme::Themes;

const POLL_VISIBLE: Duration = Duration::from_millis(1500);
const POLL_HIDDEN: Duration = Duration::from_secs(10);
const BACKOFF_MAX: Duration = Duration::from_secs(15);
/// With nothing to connect to, the loop only wakes for commands.
const IDLE: Duration = Duration::from_secs(3600);
const SHUTDOWN_GRACE: Duration = Duration::from_secs(2);
/// The profile the connection screen saves when none is active yet.
const DEFAULT_PROFILE: &str = "default";
const WORKER_STOPPED: &str = "seedfast's background worker stopped. Restart seedfast.";

/// One change to the engine's torrents or settings. An empty `hashes` means
/// every torrent, except for [`Op::Delete`], which then does nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Op {
    Start(Vec<String>),
    Stop(Vec<String>),
    Delete {
        hashes: Vec<String>,
        with_files: bool,
    },
    ForceStart {
        hashes: Vec<String>,
        on: bool,
    },
    Recheck(Vec<String>),
    Reannounce(Vec<String>),
    SetCategory {
        hashes: Vec<String>,
        category: String,
    },
    AddTags {
        hashes: Vec<String>,
        tags: Vec<String>,
    },
    RemoveTags {
        hashes: Vec<String>,
        tags: Vec<String>,
    },
    SetLocation {
        hashes: Vec<String>,
        location: String,
    },
    SetFilePriority {
        hash: String,
        ids: Vec<usize>,
        priority: Priority,
    },
    AddTrackers {
        hash: String,
        urls: Vec<String>,
    },
    RemoveTrackers {
        hash: String,
        urls: Vec<String>,
    },
    EditTracker {
        hash: String,
        from: String,
        to: String,
    },
    ToggleAltSpeed,
    /// Bytes per second; `None` is unlimited.
    SetGlobalLimits {
        down: Option<u64>,
        up: Option<u64>,
    },
}

impl Op {
    /// # Errors
    /// The session's errors.
    pub fn run(&self, session: &Session) -> Result<(), ApiError> {
        match self {
            Self::Start(hashes) => actions::start(session, hashes),
            Self::Stop(hashes) => actions::stop(session, hashes),
            Self::Delete { hashes, with_files } => actions::delete(session, hashes, *with_files),
            Self::ForceStart { hashes, on } => actions::force_start(session, hashes, *on),
            Self::Recheck(hashes) => actions::recheck(session, hashes),
            Self::Reannounce(hashes) => actions::reannounce(session, hashes),
            Self::SetCategory { hashes, category } => {
                actions::set_category(session, hashes, category)
            }
            Self::AddTags { hashes, tags } => actions::add_tags(session, hashes, tags),
            Self::RemoveTags { hashes, tags } => actions::remove_tags(session, hashes, tags),
            Self::SetLocation { hashes, location } => {
                actions::set_location(session, hashes, location)
            }
            Self::SetFilePriority {
                hash,
                ids,
                priority,
            } => actions::set_file_priority(session, hash, ids, *priority),
            Self::AddTrackers { hash, urls } => actions::add_trackers(session, hash, urls),
            Self::RemoveTrackers { hash, urls } => actions::remove_trackers(session, hash, urls),
            Self::EditTracker { hash, from, to } => actions::edit_tracker(session, hash, from, to),
            Self::ToggleAltSpeed => actions::toggle_alt_speed(session),
            Self::SetGlobalLimits { down, up } => actions::set_global_limits(session, *down, *up),
        }
    }
}

#[derive(Debug)]
pub enum Command {
    /// Sign in with what the connection screen holds; on success it becomes
    /// the active profile and the password goes to the keyring.
    Connect {
        endpoint: Endpoint,
        password: Option<String>,
    },
    SetVisible(bool),
    Run(Op),
    SaveGui(GuiState),
    ReloadThemes,
    Shutdown,
}

#[derive(Debug)]
pub enum Event {
    /// Nothing to connect to, or the engine refused: the connection screen
    /// shows, filled with `endpoint`.
    NeedsConnection {
        endpoint: Endpoint,
        error: Option<String>,
    },
    Connected {
        version: String,
    },
    Snapshot(Arc<Snapshot>),
    /// The engine stopped answering; the backend keeps retrying.
    Offline(String),
    Online,
    Alert(Alert),
    Failed(String),
    SystemDark(bool),
    Themes(Themes),
}

/// How long to wait between two polls of the engine.
#[must_use]
pub fn poll_interval(window_visible: bool) -> Duration {
    if window_visible {
        POLL_VISIBLE
    } else {
        POLL_HIDDEN
    }
}

/// The wait before retry number `attempt` (from 0) of an engine that does
/// not answer: 1, 2, 4, 8, then 15 s.
#[must_use]
pub fn backoff(attempt: u32) -> Duration {
    Duration::from_secs(1u64 << attempt.min(4)).min(BACKOFF_MAX)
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
    /// Starts the thread, which connects to the active profile right away.
    ///
    /// # Errors
    /// The thread cannot be created.
    pub fn spawn(paths: Paths, waker: Waker) -> std::io::Result<Self> {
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
                    .worker_threads(2)
                    .enable_all()
                    .build()
                {
                    Ok(runtime) => runtime,
                    Err(err) => {
                        log::error!("cannot start the backend runtime: {err}");
                        return;
                    }
                };
                runtime.block_on(run(paths, emitter, receiver));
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
    /// among it) and stops the thread.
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

/// An error the engine may get over by itself: retry instead of asking the
/// user.
fn is_transient(err: &ApiError) -> bool {
    match err {
        ApiError::Unreachable(_) | ApiError::Decode(_) => true,
        ApiError::Http { status, .. } => *status >= 500,
        ApiError::Auth | ApiError::Banned | ApiError::TooOld { .. } => false,
    }
}

/// The engine to connect to at startup, or what the connection screen
/// starts from when there is none.
fn startup_target(
    paths: &Paths,
    secrets: &dyn Secrets,
) -> (Result<(Endpoint, Option<String>), Event>, u32) {
    let config = match Config::load(paths) {
        Ok(config) => config,
        Err(err) => {
            let event = Event::NeedsConnection {
                endpoint: Endpoint::default(),
                error: Some(err.to_string()),
            };
            return (Err(event), Config::default().notifications.stall_minutes);
        }
    };
    let stall = config.notifications.stall_minutes;
    let env = |key: &str| std::env::var(key).ok();
    let target = config::resolve(&config, secrets, &env).map_err(|err| {
        let error = match err {
            ConfigError::NoProfile => None,
            err => Some(err.to_string()),
        };
        Event::NeedsConnection {
            endpoint: config.endpoint().unwrap_or_default(),
            error,
        }
    });
    (target, stall)
}

/// Signs in and, when that works, saves the profile and its password.
fn connect_and_remember(
    paths: &Paths,
    secrets: &dyn Secrets,
    endpoint: &Endpoint,
    password: Option<&str>,
) -> Result<(Session, Option<String>), String> {
    let session = Session::connect(endpoint, password).map_err(|err| err.to_string())?;
    let saved = Config::load(paths).and_then(|mut config| {
        let name = if config.active.is_empty() {
            DEFAULT_PROFILE.to_owned()
        } else {
            config.active.clone()
        };
        config::remember(
            paths,
            &mut config,
            secrets,
            &name,
            endpoint.clone(),
            password,
        )
    });
    let warning = saved
        .err()
        .map(|err| format!("Connected, but the connection was not saved: {err}"));
    Ok((session, warning))
}

struct Engine {
    paths: Arc<Paths>,
    secrets: Arc<dyn Secrets>,
    emitter: Emitter,
    refresh: Arc<Notify>,
    /// What to connect to without asking; `None` while the connection
    /// screen waits for the user.
    target: Option<(Endpoint, Option<String>)>,
    session: Option<Arc<Session>>,
    loopback: bool,
    model: Model,
    watch: Watch,
    /// Failed calls in a row, for [`backoff`].
    failures: u32,
    offline: bool,
    last: Option<Arc<Snapshot>>,
    visible: bool,
}

impl Engine {
    fn attach(&mut self, session: Session, endpoint: &Endpoint) {
        self.emitter.send(Event::Connected {
            version: session.version().to_owned(),
        });
        self.loopback = endpoint.is_loopback();
        self.session = Some(Arc::new(session));
        self.restart_sync();
        self.failures = 0;
        if std::mem::take(&mut self.offline) {
            self.emitter.send(Event::Online);
        }
    }

    /// The next poll asks for everything again (`rid=0`), and what it
    /// finds is not news.
    fn restart_sync(&mut self) {
        self.model = Model::default();
        self.watch.reset_baseline();
    }

    fn went_offline(&mut self, detail: String) -> Duration {
        self.offline = true;
        self.emitter.send(Event::Offline(detail));
        let wait = backoff(self.failures);
        self.failures = self.failures.saturating_add(1);
        wait
    }

    fn ask_for_connection(&mut self, error: &ApiError) -> Option<Duration> {
        let endpoint = self
            .target
            .take()
            .map(|(endpoint, _)| endpoint)
            .unwrap_or_default();
        self.session = None;
        self.emitter.send(Event::NeedsConnection {
            endpoint,
            error: Some(error.to_string()),
        });
        None
    }

    /// One round: connect when needed, then poll. Returns how long to wait
    /// before the next one; `None` waits for a command.
    async fn step(&mut self) -> Option<Duration> {
        if self.session.is_none() {
            let (endpoint, password) = self.target.clone()?;
            let attempt = endpoint.clone();
            let connected =
                blocking(move || Session::connect(&attempt, password.as_deref())).await?;
            match connected {
                Ok(session) => self.attach(session, &endpoint),
                Err(err) if is_transient(&err) => return Some(self.went_offline(err.to_string())),
                Err(err) => return self.ask_for_connection(&err),
            }
        }
        let session = Arc::clone(self.session.as_ref()?);
        let mut model = std::mem::take(&mut self.model);
        let (model, result) = blocking(move || {
            let result = model::sync(&session, &mut model);
            (model, result)
        })
        .await?;
        self.model = model;
        match result {
            Ok(()) => {}
            Err(err) if is_transient(&err) => {
                let wait = self.went_offline(err.to_string());
                self.restart_sync();
                return Some(wait);
            }
            Err(err) => return self.ask_for_connection(&err),
        }
        self.failures = 0;
        if std::mem::take(&mut self.offline) {
            self.emitter.send(Event::Online);
        }
        let snapshot = Snapshot::of(&self.model, self.loopback);
        for alert in self.watch.observe(Timestamp::now(), &snapshot.torrents) {
            self.emitter.send(Event::Alert(alert));
        }
        if self.last.as_deref() != Some(&snapshot) {
            let snapshot = Arc::new(snapshot);
            self.last = Some(Arc::clone(&snapshot));
            self.emitter.send(Event::Snapshot(snapshot));
        }
        Some(poll_interval(self.visible))
    }

    async fn connect(&mut self, endpoint: Endpoint, password: Option<String>) {
        let paths = Arc::clone(&self.paths);
        let secrets = Arc::clone(&self.secrets);
        let attempt = endpoint.clone();
        let typed = password.clone();
        let Some(result) = blocking(move || {
            connect_and_remember(&paths, secrets.as_ref(), &attempt, typed.as_deref())
        })
        .await
        else {
            return;
        };
        match result {
            Ok((session, warning)) => {
                self.target = Some((endpoint.clone(), password));
                self.attach(session, &endpoint);
                if let Some(warning) = warning {
                    self.emitter.send(Event::Failed(warning));
                }
                self.refresh.notify_one();
            }
            Err(error) => self.emitter.send(Event::NeedsConnection {
                endpoint,
                error: Some(error),
            }),
        }
    }

    fn run_op(&self, op: Op) {
        let Some(session) = self.session.clone() else {
            log::warn!("{op:?} dropped: not connected");
            return;
        };
        let emitter = self.emitter.clone();
        let refresh = Arc::clone(&self.refresh);
        tokio::spawn(async move {
            if let Some(Err(err)) = blocking(move || op.run(&session)).await {
                emitter.send(Event::Failed(err.to_string()));
            }
            refresh.notify_one();
        });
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

fn follow_appearance(emitter: Emitter) {
    tokio::spawn(async move {
        let publish = |dark| emitter.send(Event::SystemDark(dark));
        if let Err(err) = crate::appearance::follow(publish).await {
            log::debug!("the desktop's colour scheme is unavailable: {err}");
        }
    });
}

async fn run(paths: Paths, emitter: Emitter, mut commands: UnboundedReceiver<Command>) {
    follow_appearance(emitter.clone());
    let paths = Arc::new(paths);
    let secrets: Arc<dyn Secrets> = Arc::from(secrets_from_env());
    let startup = {
        let paths = Arc::clone(&paths);
        let secrets = Arc::clone(&secrets);
        blocking(move || startup_target(&paths, secrets.as_ref())).await
    };
    let (target, stall_minutes) = match startup {
        Some((Ok(target), stall)) => (Some(target), stall),
        Some((Err(event), stall)) => {
            emitter.send(event);
            (None, stall)
        }
        None => (None, Config::default().notifications.stall_minutes),
    };
    let mut engine = Engine {
        paths,
        secrets,
        emitter,
        refresh: Arc::new(Notify::new()),
        target,
        session: None,
        loopback: false,
        model: Model::default(),
        watch: Watch::new(Duration::from_secs(u64::from(stall_minutes) * 60)),
        failures: 0,
        offline: false,
        last: None,
        visible: true,
    };
    loop {
        let wait = engine.step().await.unwrap_or(IDLE);
        let refresh = Arc::clone(&engine.refresh);
        tokio::select! {
            command = commands.recv() => {
                let Some(command) = command else { break };
                match command {
                    Command::Shutdown => break,
                    Command::Connect { endpoint, password } => {
                        engine.connect(endpoint, password).await;
                    }
                    Command::SetVisible(visible) => engine.visible = visible,
                    Command::Run(op) => engine.run_op(op),
                    Command::SaveGui(state) => engine.save_gui(&state),
                    Command::ReloadThemes => engine.reload_themes(),
                }
            }
            () = refresh.notified() => {}
            () = tokio::time::sleep(wait) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn poll_is_slower_while_hidden() {
        assert_eq!(poll_interval(true), Duration::from_millis(1500));
        assert_eq!(poll_interval(false), Duration::from_secs(10));
    }

    #[test]
    fn offline_backoff_doubles_up_to_15_s() {
        let waits: Vec<u64> = (0..7).map(|n| backoff(n).as_secs()).collect();

        assert_eq!(waits, [1, 2, 4, 8, 15, 15, 15]);
        assert_eq!(backoff(u32::MAX).as_secs(), 15);
    }

    #[test]
    fn only_trouble_the_engine_can_get_over_is_retried() {
        assert!(is_transient(&ApiError::Unreachable("refused".into())));
        assert!(is_transient(&ApiError::Http {
            status: 503,
            body: String::new()
        }));
        assert!(!is_transient(&ApiError::Auth));
        assert!(!is_transient(&ApiError::Banned));
        assert!(!is_transient(&ApiError::Http {
            status: 404,
            body: String::new()
        }));
    }
}
