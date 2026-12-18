//! The thread that runs the engine. It owns the engine and what seedfast
//! keeps beside it, runs what the window asks and reports back as
//! [`Event`]s.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::time::Duration;

use fastframe_shell::Waker;
use seedfast_core::alerts::Alert;
use seedfast_core::paths::Paths;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

use crate::gui_state::{self, GuiState};
use crate::snapshot::Snapshot;
use crate::theme::Themes;

const SNAPSHOT_VISIBLE: Duration = Duration::from_secs(1);
const SNAPSHOT_HIDDEN: Duration = Duration::from_secs(5);
const SHUTDOWN_GRACE: Duration = Duration::from_secs(2);
const WORKER_STOPPED: &str = "seedfast's background worker stopped. Restart seedfast.";

/// One change to the torrents. An empty list means every torrent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Op {
    Start(Vec<String>),
    Stop(Vec<String>),
}

#[derive(Debug)]
pub enum Command {
    SetVisible(bool),
    Run(Op),
    SaveGui(GuiState),
    ReloadThemes,
    Shutdown,
}

#[derive(Debug)]
pub enum Event {
    /// The engine could not start; the reason, in words.
    EngineFailed(String),
    Snapshot(Arc<Snapshot>),
    Alert(Alert),
    Failed(String),
    SystemDark(bool),
    Themes(Themes),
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

struct Worker {
    paths: Arc<Paths>,
    emitter: Emitter,
    visible: bool,
}

impl Worker {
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
    let mut worker = Worker {
        paths: Arc::new(paths),
        emitter,
        visible: true,
    };
    loop {
        let wait = poll_interval(worker.visible);
        tokio::select! {
            command = commands.recv() => {
                let Some(command) = command else { break };
                match command {
                    Command::Shutdown => break,
                    Command::SetVisible(visible) => worker.visible = visible,
                    Command::Run(op) => log::debug!("{op:?}"),
                    Command::SaveGui(state) => worker.save_gui(&state),
                    Command::ReloadThemes => worker.reload_themes(),
                }
            }
            () = tokio::time::sleep(wait) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn poll_is_slower_while_hidden() {
        assert_eq!(poll_interval(true), Duration::from_secs(1));
        assert_eq!(poll_interval(false), Duration::from_secs(5));
    }
}
