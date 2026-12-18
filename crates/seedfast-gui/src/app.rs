//! The app that outlives its window: it owns the backend and the state the
//! screens show, and applies the actions they emit.

use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant};

use fastframe_shell::window::Geometry;
use fastframe_shell::{Closed, Headless, Resident, Waker};
use seedfast_core::endpoint::Endpoint;
use seedfast_core::paths::Paths;

use crate::backend::{Backend, Command, Event};
use crate::gui_state::GuiState;
use crate::instance::{Inbox, Request};
use crate::snapshot::Snapshot;
use crate::theme::{self, Palette, ThemeChoice, Themes};
use crate::ui::{self, Action, ConnectView, ViewModel};

const APP_ID: &str = "seedfast-gui";
const TITLE: &str = "Torrents";
/// The palette file the Noctalia template writes. Without it, the built-in
/// palette that matches the desktop's light or dark preference.
const THEME_FILE: &str = "noctalia.json";
/// A change to the window's state is saved this long after the last one.
const SAVE_AFTER: Duration = Duration::from_secs(1);
/// The idle pause while the window is hidden (the waker ends it early).
const HEADLESS_PAUSE: Duration = Duration::from_secs(30);

/// The window class the compositor and desktop entry know the app by: the
/// Flatpak app id inside the sandbox, whose exported entry carries it.
#[must_use]
pub fn app_id() -> &'static str {
    static ID: LazyLock<String> = LazyLock::new(|| fastframe_desktop::desktop_entry(APP_ID));
    &ID
}

/// What the app means to do when the window closes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CloseIntent {
    /// The user closed the window with its own button.
    Unplanned,
    /// Close only to open a fresh window at once.
    Reopen,
    Quit,
}

#[derive(Debug)]
pub struct App {
    backend: Backend,
    inbox: Inbox,
    gui: GuiState,
    gui_dirty_since: Option<Instant>,
    geometry: Geometry,
    themes: Themes,
    /// The desktop's colour scheme once the portal has answered.
    system_dark: Option<bool>,
    installed: Option<Palette>,
    connect: Option<ConnectView>,
    snapshot: Option<Arc<Snapshot>>,
    offline: Option<String>,
    error: Option<String>,
    /// Magnets and `.torrent` paths handed to this run, oldest first.
    adds: Vec<String>,
    window_hidden: bool,
    reported_visible: Option<bool>,
    title_set: bool,
    close: CloseIntent,
    wants_show: bool,
    actions: Vec<Action>,
}

impl App {
    /// Starts the backend, which connects to the active profile at once.
    ///
    /// # Errors
    /// The backend thread cannot be created.
    pub fn new(paths: &Paths, waker: &Waker, inbox: Inbox, gui: GuiState) -> std::io::Result<Self> {
        let backend = Backend::spawn(paths.clone(), waker.clone())?;
        Ok(Self {
            backend,
            inbox,
            geometry: gui.window.into(),
            gui,
            gui_dirty_since: None,
            themes: Themes::load(&paths.themes_dir()),
            system_dark: None,
            installed: None,
            connect: None,
            snapshot: None,
            offline: None,
            error: None,
            adds: Vec::new(),
            window_hidden: false,
            reported_visible: None,
            title_set: false,
            close: CloseIntent::Unplanned,
            wants_show: false,
            actions: Vec::new(),
        })
    }

    /// What shows where the interface paints nothing: the window colour.
    #[must_use]
    pub fn window_colour(&self) -> egui::Color32 {
        self.palette().window
    }

    /// The window's remembered geometry, for the next window.
    #[must_use]
    pub fn geometry(&self) -> Geometry {
        self.geometry
    }

    fn palette(&self) -> Palette {
        *self.themes.resolve(
            &ThemeChoice::Named(THEME_FILE.to_owned()),
            self.system_dark.unwrap_or(true),
        )
    }

    fn view_model(&self) -> ViewModel {
        ViewModel {
            connect: self.connect.clone(),
            snapshot: self.snapshot.clone(),
            offline: self.offline.clone(),
            error: self.error.clone(),
            sidebar_width: self.gui.sidebar_width,
        }
    }

    fn mark_gui_dirty(&mut self) {
        self.gui_dirty_since.get_or_insert_with(Instant::now);
    }

    fn save_gui(&mut self) {
        if self.gui_dirty_since.take().is_some() {
            self.backend.send(Command::SaveGui(self.gui.clone()));
        }
    }

    /// The work every frame does, with or without a window: backend events,
    /// requests from other processes, saving.
    fn background_frame(&mut self, ctx: &egui::Context) {
        for event in self.backend.events() {
            self.handle_event(event);
        }
        self.drain_inbox();
        let visible = !self.window_hidden;
        if self.reported_visible != Some(visible) {
            self.reported_visible = Some(visible);
            self.backend.send(Command::SetVisible(visible));
        }
        if let Some(since) = self.gui_dirty_since {
            if since.elapsed() >= SAVE_AFTER {
                self.save_gui();
            } else {
                ctx.request_repaint_after(SAVE_AFTER);
            }
        }
        self.apply_actions(ctx);
    }

    fn handle_event(&mut self, event: Event) {
        match event {
            Event::NeedsConnection { endpoint, error } => {
                self.connect = Some(ConnectView {
                    endpoint,
                    error,
                    busy: false,
                });
                self.snapshot = None;
                self.offline = None;
                self.wants_show = true;
            }
            Event::Connected { version } => {
                log::info!("connected to qBittorrent {version}");
                self.connect = None;
            }
            Event::Snapshot(snapshot) => self.snapshot = Some(snapshot),
            Event::Offline(detail) => self.offline = Some(detail),
            Event::Online => self.offline = None,
            Event::Alert(alert) => log::info!("{alert:?}"),
            Event::Failed(text) => self.error = Some(text),
            Event::SystemDark(dark) => self.system_dark = Some(dark),
            Event::Themes(themes) => self.themes = themes,
        }
    }

    fn drain_inbox(&mut self) {
        for request in self.inbox.drain() {
            match request {
                Request::Show => self.wants_show = true,
                Request::ReloadThemes => self.backend.send(Command::ReloadThemes),
                Request::Add(target) => {
                    self.adds.push(target);
                    self.wants_show = true;
                }
            }
        }
    }

    /// Called from `eframe::App::logic`, which runs for every window state.
    pub fn window_logic(&mut self, ctx: &egui::Context) {
        if self.geometry.remember(ctx) {
            self.gui.window = self.geometry.into();
            self.mark_gui_dirty();
        }
        self.background_frame(ctx);
        if std::mem::take(&mut self.wants_show) {
            self.show_window(ctx);
        }
        // After the events are in: a new system scheme or theme file must
        // reach this frame.
        self.sync_theme(ctx);
    }

    fn sync_theme(&mut self, ctx: &egui::Context) {
        let palette = self.palette();
        if self.installed == Some(palette) {
            return;
        }
        if self.installed.is_none() {
            theme::install(ctx, &palette);
        } else {
            theme::apply(ctx, &palette);
        }
        self.installed = Some(palette);
        ctx.request_repaint();
    }

    /// Draws the window and applies what the user asked for.
    pub fn frame_ui(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        if !std::mem::replace(&mut self.title_set, true) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(TITLE.to_owned()));
        }
        let actions = ui::root(ui, &self.view_model());
        // An action changes what the next frame draws; without this the
        // window shows the old state until the next input.
        if !actions.is_empty() {
            ctx.request_repaint();
        }
        self.actions.extend(actions);
        self.apply_actions(&ctx);
    }

    /// A new window exists: it starts with nothing installed or titled.
    pub fn attach(&mut self, ctx: &egui::Context) {
        self.window_hidden = false;
        self.wants_show = false;
        self.close = CloseIntent::Unplanned;
        self.installed = None;
        self.title_set = false;
        self.reported_visible = None;
        // Before the first frame: egui applies new fonts at the start of
        // the next pass, and the interface asks for Inter's weights at once.
        self.sync_theme(ctx);
        theme::follow_text_rendering(ctx);
    }

    fn apply_actions(&mut self, ctx: &egui::Context) {
        for action in std::mem::take(&mut self.actions) {
            self.apply(action, ctx);
        }
    }

    fn apply(&mut self, action: Action, ctx: &egui::Context) {
        match action {
            Action::Connect {
                url,
                username,
                password,
            } => {
                let endpoint = Endpoint { url, username };
                if let Some(view) = &mut self.connect {
                    view.endpoint = endpoint.clone();
                    view.error = None;
                    view.busy = true;
                }
                self.backend.send(Command::Connect { endpoint, password });
            }
            Action::Op(op) => {
                self.error = None;
                self.backend.send(Command::Run(op));
            }
            Action::HideWindow => {
                ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
            }
            Action::Quit => {
                self.close = CloseIntent::Quit;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
    }

    fn show_window(&mut self, ctx: &egui::Context) {
        let wayland = std::env::var_os("WAYLAND_DISPLAY").is_some();
        if self.window_hidden {
            // The shell's headless loop makes the window.
            self.wants_show = true;
        } else if wayland && fastframe_shell::window::raise_on_compositor() {
            // The compositor focused the existing window.
        } else if wayland {
            // Wayland drops a programmatic focus or unminimize request, so a
            // covered or minimized window cannot come forward that way:
            // close it and let the shell open a fresh one at once.
            self.close = CloseIntent::Reopen;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        } else {
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        }
    }
}

impl Resident for App {
    fn closed(&self) -> Closed {
        match self.close {
            CloseIntent::Reopen => Closed::Reopen,
            CloseIntent::Unplanned | CloseIntent::Quit => Closed::Quit,
        }
    }

    fn window_gone(&mut self) {
        self.window_hidden = true;
        self.wants_show = false;
        self.close = CloseIntent::Unplanned;
        self.save_gui();
    }

    fn headless_frame(&mut self, ctx: &egui::Context) -> Headless {
        self.background_frame(ctx);
        if self.close == CloseIntent::Quit {
            Headless::Quit
        } else if self.wants_show {
            Headless::Show
        } else {
            Headless::WaitFor(HEADLESS_PAUSE)
        }
    }

    fn shutdown(&mut self) {
        self.save_gui();
        self.backend.shutdown();
    }
}
