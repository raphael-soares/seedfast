//! The app that outlives its window: it owns the backend and the state the
//! screens show, and applies the actions they emit.

use std::collections::{BTreeSet, VecDeque};
use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant};

use fastframe_shell::window::Geometry;
use fastframe_shell::{Closed, Headless, Resident, Waker};
use jiff::Timestamp;
use seedfast_core::alerts::Alert;
use seedfast_core::config::Config;
use seedfast_core::engine::{AddRequest, AddSource};
use seedfast_core::magnet::{display_name_of_magnet, info_hash_of_magnet};
use seedfast_core::model::Filter;
use seedfast_core::paths::Paths;
use seedfast_core::secret::{Secrets, secrets_from_env};
use seedfast_core::torrent_file::info_hash_of_file;

use crate::backend::{Backend, Command, Event, Op};
use crate::gui_state::GuiState;
use crate::instance::{Inbox, Request};
use crate::notify::Notifier;
use crate::snapshot::Snapshot;
use crate::theme::{self, Palette, ThemeChoice, Themes};
use crate::tray::{Tray, TrayAction};
use crate::ui::{
    self, Action, AddAction, AddView, DetailView, FolderPurpose, ImportView, InspectState,
    LogLevel, LogLine, SettingsView, ViewModel,
};

const APP_ID: &str = "seedfast-gui";
const TITLE: &str = "Torrents";
/// The palette file the Noctalia template writes. Without it, the built-in
/// palette that matches the desktop's light or dark preference.
const THEME_FILE: &str = "noctalia.json";
/// A change to the window's state is saved this long after the last one.
const SAVE_AFTER: Duration = Duration::from_secs(1);
/// The idle pause while the window is hidden (the waker ends it early).
const HEADLESS_PAUSE: Duration = Duration::from_secs(30);
/// The log view keeps this many lines.
const LOG_LINES: usize = 500;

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
    /// The tray shows: the window goes, the app stays.
    Hide,
    Quit,
}

#[derive(Debug)]
#[expect(clippy::struct_excessive_bools, reason = "independent window flags")]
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
    snapshot: Option<Arc<Snapshot>>,
    engine_failed: Option<String>,
    /// The configuration the engine started with, or failed to start with;
    /// `None` until the first answer.
    config: Option<Config>,
    error: Option<String>,
    filter: Filter,
    search: String,
    selection: BTreeSet<String>,
    add: Option<AddView>,
    deleting: Option<Vec<String>>,
    detail: Option<DetailView>,
    settings: Option<SettingsView>,
    api_password_saved: bool,
    log: VecDeque<LogLine>,
    log_open: bool,
    window_hidden: bool,
    reported_visible: Option<bool>,
    title_set: bool,
    close: CloseIntent,
    wants_show: bool,
    actions: Vec<Action>,
    tray: Option<Tray>,
    notifier: Notifier,
}

impl App {
    /// Starts the backend, which starts the engine at once.
    ///
    /// # Errors
    /// The backend thread cannot be created.
    pub fn new(paths: &Paths, waker: &Waker, inbox: Inbox, gui: GuiState) -> std::io::Result<Self> {
        Self::with_secrets(paths, waker, inbox, gui, secrets_from_env())
    }

    /// [`App::new`] with the keyring replaced, for tests.
    ///
    /// # Errors
    /// The backend thread cannot be created.
    pub fn with_secrets(
        paths: &Paths,
        waker: &Waker,
        inbox: Inbox,
        gui: GuiState,
        secrets: Box<dyn Secrets>,
    ) -> std::io::Result<Self> {
        let backend = Backend::spawn(paths.clone(), waker.clone(), secrets)?;
        let notifier = Notifier::new(inbox.clone(), waker.clone());
        let tray = Tray::spawn(waker);
        if tray.is_none() {
            log::warn!("no tray item: closing the window will minimize it");
        }
        Ok(Self {
            backend,
            inbox,
            geometry: gui.window.into(),
            gui,
            gui_dirty_since: None,
            themes: Themes::load(&paths.themes_dir()),
            system_dark: None,
            installed: None,
            snapshot: None,
            engine_failed: None,
            config: None,
            error: None,
            filter: Filter::All,
            search: String::new(),
            selection: BTreeSet::new(),
            add: None,
            deleting: None,
            detail: None,
            settings: None,
            api_password_saved: false,
            log: VecDeque::new(),
            log_open: false,
            window_hidden: false,
            reported_visible: None,
            title_set: false,
            close: CloseIntent::Unplanned,
            wants_show: false,
            actions: Vec::new(),
            tray,
            notifier,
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
            snapshot: self.snapshot.clone(),
            engine_failed: self.engine_failed.clone(),
            error: self.error.clone(),
            config: self.config.clone(),
            sidebar_width: self.gui.sidebar_width,
            filter: self.filter.clone(),
            search: self.search.clone(),
            selection: self.selection.clone(),
            columns: self.gui.columns.clone(),
            sort: self.gui.sort,
            add: self.add.clone(),
            deleting: self.deleting.clone(),
            detail: self.detail.clone(),
            settings: self.settings.clone().map(|settings| SettingsView {
                api_password_saved: self.api_password_saved,
                ..settings
            }),
            log: self
                .log_open
                .then(|| self.log.iter().cloned().collect::<Arc<[LogLine]>>()),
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
        self.sync_tray();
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
            Event::EngineFailed { reason, config } => {
                self.engine_failed = Some(reason);
                self.config = Some(config);
                self.snapshot = None;
                self.wants_show = true;
            }
            Event::Running(config) => {
                self.engine_failed = None;
                self.config = Some(config);
            }
            Event::Snapshot(snapshot) => {
                self.selection
                    .retain(|hash| snapshot.torrents.iter().any(|t| &t.hash == hash));
                self.snapshot = Some(snapshot);
            }
            Event::Detail(data) => {
                if let Some(detail) = &mut self.detail
                    && detail.hash == data.hash
                {
                    detail.data = Some(data);
                }
            }
            Event::Inspected(result) => {
                if let Some(add) = &mut self.add {
                    add.inspect = Some(match result {
                        Ok(inspected) => InspectState::Ready(Arc::new(inspected)),
                        Err(reason) => InspectState::Failed(reason),
                    });
                }
            }
            Event::FolderPicked { purpose, path } => {
                if let Some(path) = path {
                    self.folder_picked(purpose, path);
                }
            }
            Event::TorrentLoaded { name, bytes } => {
                let add = self
                    .add
                    .get_or_insert_with(|| AddView::new(self.gui.last_category.clone()));
                add.label = name;
                self.wants_show = true;
                self.take_source(AddSource::Bytes(bytes));
            }
            Event::Added(hash) => {
                let name = self.name_of(&hash);
                self.log(LogLevel::Info, format!("Added {name}"));
            }
            Event::Exists(hash) => self.select_existing(&hash),
            Event::ApiPassword(saved) => self.api_password_saved = saved,
            Event::Imported(result) => {
                let view = match result {
                    Ok(report) => {
                        self.log(
                            LogLevel::Info,
                            format!(
                                "Imported {} torrents ({} already here, {} failed)",
                                report.added.len(),
                                report.skipped_known.len(),
                                report.failed.len()
                            ),
                        );
                        ImportView::Done(report)
                    }
                    Err(reason) => {
                        self.log(LogLevel::Error, format!("Import failed: {reason}"));
                        ImportView::Failed(reason)
                    }
                };
                if let Some(settings) = &mut self.settings {
                    settings.import = Some(view);
                }
            }
            Event::Alert(alert) => {
                let (level, text) = alert_line(&alert);
                self.log(level, text);
                self.notifier.show(&alert);
            }
            Event::Notice(text) => {
                self.log(LogLevel::Warning, text.clone());
                self.error = Some(text);
            }
            Event::Failed(text) => {
                self.log(LogLevel::Error, text.clone());
                self.error = Some(text);
            }
            Event::SystemDark(dark) => self.system_dark = Some(dark),
            Event::Themes(themes) => self.themes = themes,
            Event::Terminate => self.actions.push(Action::Quit),
        }
    }

    fn drain_inbox(&mut self) {
        for request in self.inbox.drain() {
            match request {
                Request::Show => self.wants_show = true,
                Request::ReloadThemes => self.backend.send(Command::ReloadThemes),
                Request::Add(target) => {
                    self.wants_show = true;
                    self.add_target(target);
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
        self.handle_close_request(ctx);
        self.background_frame(ctx);
        if std::mem::take(&mut self.wants_show) {
            self.show_window(ctx);
        }
        // After the events are in: a new system scheme or theme file must
        // reach this frame.
        self.sync_theme(ctx);
    }

    fn handle_close_request(&mut self, ctx: &egui::Context) {
        if !ctx.input(|input| input.viewport().close_requested()) {
            return;
        }
        match (self.close, self.tray_shown()) {
            (CloseIntent::Unplanned, true) => self.close = CloseIntent::Hide,
            (CloseIntent::Unplanned, false) => {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
            }
            _ => {}
        }
    }

    fn tray_shown(&self) -> bool {
        self.tray.as_ref().is_some_and(Tray::is_shown)
    }

    fn sync_tray(&mut self) {
        let running = self.engine_failed.is_none() && self.snapshot.is_some();
        let Some(tray) = &mut self.tray else {
            return;
        };
        tray.update(self.snapshot.as_deref(), running);
        for action in tray.events() {
            match action {
                TrayAction::Open => self.wants_show = true,
                TrayAction::StopAll => self.actions.push(Action::Op(Op::Stop(Vec::new()))),
                TrayAction::ResumeAll => self.actions.push(Action::Op(Op::Start(Vec::new()))),
                TrayAction::Quit => self.actions.push(Action::Quit),
            }
        }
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
        if let Some(tray) = &mut self.tray {
            tray.attach();
        }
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
            Action::ResizeSidebar(width) => {
                self.gui.sidebar_width = width;
                self.mark_gui_dirty();
            }
            Action::SelectFilter(filter) => self.filter = filter,
            Action::Search(text) => self.search = text,
            Action::SetSelection(selection) => self.selection = selection,
            Action::SortBy(column) => {
                let sort = &mut self.gui.sort;
                if sort.column == column {
                    sort.descending = !sort.descending;
                } else {
                    sort.column = column;
                    sort.descending = false;
                }
                self.mark_gui_dirty();
            }
            Action::SetColumns(columns) => {
                self.gui.columns = columns;
                self.mark_gui_dirty();
            }
            Action::OpenAdd => {
                self.add = Some(AddView::new(self.gui.last_category.clone()));
            }
            Action::Add(action) => self.apply_add(action),
            Action::AskDelete(hashes) => self.deleting = Some(hashes),
            Action::CancelDelete => self.deleting = None,
            Action::ConfirmDelete { with_files } => {
                if let Some(hashes) = self.deleting.take() {
                    if self
                        .detail
                        .as_ref()
                        .is_some_and(|detail| hashes.contains(&detail.hash))
                    {
                        self.close_detail();
                    }
                    self.backend
                        .send(Command::Run(Op::Delete { hashes, with_files }));
                }
            }
            Action::PickFolder(purpose) => self.backend.send(Command::PickFolder(purpose)),
            Action::OpenFolder(path) => self.backend.send(Command::OpenFolder(path)),
            Action::ShowDetail(hash) => {
                self.backend.send(Command::Detail(Some(hash.clone())));
                self.selection = BTreeSet::from([hash.clone()]);
                self.detail = Some(DetailView {
                    hash,
                    tab: ui::DetailTab::default(),
                    data: None,
                });
            }
            Action::SelectDetailTab(tab) => {
                if let Some(detail) = &mut self.detail {
                    detail.tab = tab;
                }
            }
            Action::CloseDetail => self.close_detail(),
            Action::SetAltLimits(on) => {
                if let Some(mut config) = self.config.clone() {
                    config.limits.alt_on = on;
                    self.backend.send(Command::SaveConfig(config));
                }
            }
            Action::ToggleLog => self.log_open = !self.log_open,
            Action::DismissError => self.error = None,
            Action::OpenSettings => {
                self.settings.get_or_insert_with(SettingsView::default);
            }
            Action::CloseSettings => self.settings = None,
            Action::SelectSettingsPane(pane) => {
                if let Some(settings) = &mut self.settings {
                    settings.pane = pane;
                }
            }
            Action::SaveConfig(config) => self.backend.send(Command::SaveConfig(*config)),
            Action::SetApiPassword(password) => {
                self.backend.send(Command::SetApiPassword(password));
            }
            Action::SaveCategory { name, folder } => {
                self.backend.send(Command::SaveCategory { name, folder });
            }
            Action::RemoveCategory(name) => self.backend.send(Command::RemoveCategory(name)),
        }
    }

    fn close_detail(&mut self) {
        self.detail = None;
        self.backend.send(Command::Detail(None));
    }

    fn apply_add(&mut self, action: AddAction) {
        match action {
            AddAction::Cancel => {
                self.backend.send(Command::CancelInspect);
                self.add = None;
            }
            AddAction::Magnet(text) => {
                let text = text.trim().to_owned();
                if let Some(add) = &mut self.add {
                    add.label = display_name_of_magnet(&text).unwrap_or_default();
                }
                self.take_source(AddSource::Magnet(text));
            }
            AddAction::PickFile => self.backend.send(Command::PickTorrentFile),
            AddAction::SetCategory(category) => {
                if let Some(add) = &mut self.add {
                    add.category = category;
                }
            }
            AddAction::PickSavePath => self
                .backend
                .send(Command::PickFolder(FolderPurpose::AddSavePath)),
            AddAction::ClearSavePath => {
                if let Some(add) = &mut self.add {
                    add.save_path = None;
                }
            }
            AddAction::Confirm {
                only_files,
                stopped,
            } => self.confirm_add(only_files, stopped),
        }
    }

    /// A magnet or `.torrent` the sheet now holds. One already in the list
    /// selects that row and closes the sheet: nothing is added or removed.
    fn take_source(&mut self, source: AddSource) {
        let check = check_source(&source, self.snapshot.as_deref());
        let Some(add) = &mut self.add else {
            return;
        };
        match check {
            SourceCheck::Invalid => {
                add.source = None;
                add.inspect = Some(InspectState::Failed(
                    "This is not a magnet link or a torrent file.".to_owned(),
                ));
            }
            SourceCheck::Known(hash) => {
                self.backend.send(Command::CancelInspect);
                self.add = None;
                self.select_existing(&hash);
            }
            SourceCheck::New => {
                add.source = Some(source.clone());
                add.inspect = Some(InspectState::Fetching);
                self.backend.send(Command::Inspect(source));
            }
        }
    }

    fn confirm_add(&mut self, only_files: Option<Vec<usize>>, stopped: bool) {
        let Some(add) = self.add.take() else {
            return;
        };
        let Some(source) = add.source else {
            self.add = Some(add);
            return;
        };
        self.backend.send(Command::CancelInspect);
        let source = match add.inspect {
            Some(InspectState::Ready(inspected)) => {
                AddSource::Bytes(inspected.torrent_bytes.clone())
            }
            _ => source,
        };
        if self.gui.last_category != add.category {
            self.gui.last_category.clone_from(&add.category);
            self.mark_gui_dirty();
        }
        self.backend.send(Command::Add(AddRequest {
            category: add.category,
            save_path: add.save_path,
            only_files,
            stopped,
            ..AddRequest::new(source)
        }));
    }

    /// A magnet or a path to a `.torrent` from another process or a drop.
    fn add_target(&mut self, target: String) {
        if target.starts_with("magnet:") {
            self.add = Some(AddView::new(self.gui.last_category.clone()));
            self.apply_add(AddAction::Magnet(target));
        } else {
            let path = target.strip_prefix("file://").unwrap_or(&target);
            self.backend.send(Command::LoadTorrent(path.into()));
        }
    }

    fn select_existing(&mut self, hash: &str) {
        self.filter = Filter::All;
        self.search.clear();
        self.selection = BTreeSet::from([hash.to_owned()]);
        let name = self.name_of(hash);
        self.error = Some(format!("{name} is already in the list."));
    }

    fn folder_picked(&mut self, purpose: FolderPurpose, path: std::path::PathBuf) {
        match purpose {
            FolderPurpose::AddSavePath => {
                if let Some(add) = &mut self.add {
                    add.save_path = Some(path);
                }
            }
            FolderPurpose::Move(hashes) => {
                self.backend
                    .send(Command::Run(Op::Relocate { hashes, to: path }));
            }
            FolderPurpose::DownloadDir => {
                if let Some(mut config) = self.config.clone() {
                    config.engine.download_dir = path;
                    self.backend.send(Command::SaveConfig(config));
                }
            }
            FolderPurpose::CategoryFolder(name) => {
                self.backend.send(Command::SaveCategory {
                    name,
                    folder: Some(path),
                });
            }
            FolderPurpose::Import => {
                if let Some(settings) = &mut self.settings {
                    settings.import = Some(ImportView::Running);
                }
                self.backend.send(Command::Import(path));
            }
        }
    }

    fn name_of(&self, hash: &str) -> String {
        self.snapshot
            .as_ref()
            .and_then(|s| s.torrents.iter().find(|t| t.hash == hash))
            .map_or_else(|| hash.to_owned(), |t| t.name.clone())
    }

    fn log(&mut self, level: LogLevel, text: String) {
        if self.log.len() == LOG_LINES {
            self.log.pop_front();
        }
        self.log.push_back(LogLine {
            at: Timestamp::now(),
            level,
            text,
        });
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

/// What the add sheet does with a source.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SourceCheck {
    Invalid,
    /// Already in the list: select it, add nothing.
    Known(String),
    New,
}

#[must_use]
pub fn check_source(source: &AddSource, snapshot: Option<&Snapshot>) -> SourceCheck {
    let hash = match source {
        AddSource::Magnet(text) => info_hash_of_magnet(text),
        AddSource::Bytes(bytes) => info_hash_of_file(bytes).ok(),
    };
    let Some(hash) = hash else {
        return SourceCheck::Invalid;
    };
    if snapshot.is_some_and(|s| s.torrents.iter().any(|t| t.hash == hash)) {
        SourceCheck::Known(hash)
    } else {
        SourceCheck::New
    }
}

fn alert_line(alert: &Alert) -> (LogLevel, String) {
    match alert {
        Alert::Finished { name, .. } => (LogLevel::Info, format!("{name} finished downloading")),
        Alert::Stalled { name, minutes, .. } => (
            LogLevel::Warning,
            format!("{name} has made no progress for {minutes} minutes"),
        ),
        Alert::Errored {
            name,
            missing_files: true,
            ..
        } => (LogLevel::Error, format!("{name}: files are missing")),
        Alert::Errored { name, .. } => (LogLevel::Error, format!("{name} stopped with an error")),
    }
}

impl Resident for App {
    fn closed(&self) -> Closed {
        match self.close {
            CloseIntent::Reopen => Closed::Reopen,
            CloseIntent::Hide => Closed::Hide,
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

    /// Without a tray item there is no way back to a hidden window, so the
    /// window opens as usual.
    fn start_hidden(&mut self) -> bool {
        let Some(tray) = &mut self.tray else {
            return false;
        };
        tray.create_item();
        true
    }

    fn shutdown(&mut self) {
        self.save_gui();
        self.backend.shutdown();
    }
}

#[cfg(test)]
mod tests {
    use seedfast_core::model::{ServerState, Torrent};
    use seedfast_core::secret::Memory;

    use super::*;

    const HASH: &str = "0123456789abcdef0123456789abcdef01234567";

    fn snapshot_with(hash: &str) -> Snapshot {
        let torrent = Torrent {
            hash: hash.into(),
            ..Torrent::default()
        };
        Snapshot::of(vec![torrent], [], ServerState::default())
    }

    #[test]
    fn known_magnet_selects_the_existing_row_instead_of_adding() {
        let magnet = AddSource::Magnet(format!("magnet:?xt=urn:btih:{}", HASH.to_uppercase()));

        let check = check_source(&magnet, Some(&snapshot_with(HASH)));

        assert_eq!(check, SourceCheck::Known(HASH.to_owned()));
    }

    #[test]
    fn new_magnet_is_inspected_and_garbage_is_refused() {
        let magnet = AddSource::Magnet(format!("magnet:?xt=urn:btih:{HASH}"));
        let other = snapshot_with("ffffffffffffffffffffffffffffffffffffffff");

        assert_eq!(check_source(&magnet, Some(&other)), SourceCheck::New);
        assert_eq!(
            check_source(&AddSource::Magnet("hello".into()), None),
            SourceCheck::Invalid
        );
        assert_eq!(
            check_source(&AddSource::Bytes(b"not bencode".to_vec()), None),
            SourceCheck::Invalid
        );
    }

    fn app(root: &std::path::Path) -> App {
        let paths = Paths::under(root);
        std::fs::create_dir_all(paths.config_file().parent().unwrap()).unwrap();
        std::fs::write(paths.config_file(), "engine = [").unwrap();
        App::with_secrets(
            &paths,
            &Waker::default(),
            Inbox::default(),
            GuiState::default(),
            Box::new(Memory::default()),
        )
        .unwrap()
    }

    #[test]
    fn a_failed_engine_start_keeps_the_config_so_settings_can_edit_it() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = app(dir.path());
        let mut config = Config::default();
        config.engine.listen_port = 9386;

        app.handle_event(Event::EngineFailed {
            reason: "port in use".to_owned(),
            config: config.clone(),
        });

        let vm = app.view_model();
        assert_eq!(vm.engine_failed.as_deref(), Some("port in use"));
        assert_eq!(vm.config, Some(config));
    }

    #[test]
    fn a_termination_signal_quits_the_app() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = app(dir.path());

        app.handle_event(Event::Terminate);
        app.apply_actions(&egui::Context::default());

        assert_eq!(app.close, CloseIntent::Quit);
    }
}
