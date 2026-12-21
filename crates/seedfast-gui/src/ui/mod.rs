//! The screens. Each draws from a read-only [`ViewModel`] and returns the
//! [`Action`]s the user took; the app applies them.

pub mod add_sheet;
pub mod delete;
pub mod detail;
pub mod file_tree;
pub mod format;
pub mod list;
pub mod log;
pub mod menu;
pub mod settings;
pub mod sidebar;
pub mod tag_editor;
pub mod toast;
pub mod toolbar;
pub mod widgets;

use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use egui::Ui;
use jiff::Timestamp;
use seedfast_core::config::Config;
use seedfast_core::engine::{AddSource, Inspected};
use seedfast_core::import::{ImportReport, Source};
use seedfast_core::magnet::info_hash_of_magnet;
use seedfast_core::model::{Filter, Torrent};

use crate::backend::Op;
use crate::gui_state::{Column, Sort};
use crate::icons::Icon;
use crate::snapshot::{DetailData, Snapshot};
use crate::theme::{self, ThemeChoice, Themes};

use widgets::empty_state;

/// The window's title.
pub const TITLE: &str = "Torrents";

#[derive(Debug, Clone, PartialEq)]
pub enum InspectState {
    /// A magnet waits for its metadata from peers.
    Fetching,
    Ready(Arc<Inspected>),
    Failed(String),
}

/// The add sheet while it is open.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct AddView {
    /// `None` until a magnet is pasted or a file chosen.
    pub source: Option<AddSource>,
    /// The info-hash of `source`; empty without one.
    pub hash: String,
    /// What the sheet calls the torrent before its name is known: the
    /// magnet's `dn` or the file's name.
    pub label: String,
    pub inspect: Option<InspectState>,
    pub category: String,
    /// In the order they were added, each once.
    pub tags: Vec<String>,
    /// A folder the user chose; `None` uses the category's folder.
    pub save_path: Option<PathBuf>,
    /// Bytes left on the disk of the folder the torrent goes to; `None`
    /// until the backend answers.
    pub free: Option<u64>,
}

impl AddView {
    #[must_use]
    pub fn new(category: String) -> Self {
        Self {
            category,
            ..Self::default()
        }
    }

    /// Where the torrent goes: the chosen folder, else the category's.
    /// `None` until the engine has said which folders it uses.
    #[must_use]
    pub fn folder<'a>(&'a self, snapshot: Option<&'a Snapshot>) -> Option<&'a Path> {
        match &self.save_path {
            Some(chosen) => Some(chosen),
            None => snapshot.map(|snapshot| snapshot.folder_for(&self.category)),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AddAction {
    Cancel,
    /// The text in the magnet field, when the user commits it.
    Magnet(String),
    /// Opens the file chooser for a `.torrent`.
    PickFile,
    SetCategory(String),
    PickSavePath,
    /// Back to the category's folder.
    ClearSavePath,
    AddTag(String),
    RemoveTag(String),
    Confirm {
        /// `None` downloads every file.
        only_files: Option<Vec<usize>>,
        stopped: bool,
    },
}

/// The torrents a drag carries, in the list's order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DraggedTorrents(pub Vec<String>);

/// The category a drag carries, by path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DraggedCategory(pub String);

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum DetailTab {
    #[default]
    General,
    Files,
    Trackers,
    Peers,
}

/// The detail pane while it shows one torrent.
#[derive(Debug, Clone, PartialEq)]
pub struct DetailView {
    pub hash: String,
    pub tab: DetailTab,
    /// `None` until the backend answers.
    pub data: Option<Arc<DetailData>>,
}

/// What a folder chooser is for; the answer goes back with it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FolderPurpose {
    AddSavePath,
    Move(Vec<String>),
    DownloadDir,
    TorrentCopies,
    CategoryFolder(String),
    Import,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum SettingsPane {
    #[default]
    General,
    Appearance,
    Connection,
    Speed,
    Seeding,
    /// Radarr and Sonarr.
    Api,
    Notifications,
    Import,
}

/// Shown wherever an import is offered while qBittorrent's lockfile exists.
pub const QBITTORRENT_OPEN: &str =
    "qBittorrent looks open. Quit it first, or both will download the same files.";

#[derive(Debug, Clone, PartialEq)]
pub enum ImportView {
    Running,
    Done(Arc<ImportReport>),
    Failed(String),
}

/// The settings window while it is open. Every change applies at once.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SettingsView {
    pub pane: SettingsPane,
    /// The keyring holds a password for the API.
    pub api_password_saved: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogLevel {
    Info,
    Warning,
    Error,
}

/// One line of the log view.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogLine {
    pub at: Timestamp,
    pub level: LogLevel,
    pub text: String,
}

/// The palette files of the themes folder, as the Appearance pane lists them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ThemeFiles {
    /// File names, sorted.
    pub names: Vec<String>,
    /// One line per file that could not be used.
    pub errors: Vec<String>,
}

impl ThemeFiles {
    #[must_use]
    pub fn of(themes: &Themes) -> Self {
        Self {
            names: themes.names(),
            errors: themes.errors().to_vec(),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ViewModel {
    /// The engine's state; `None` until the first poll answers.
    pub snapshot: Option<Arc<Snapshot>>,
    /// Why the engine could not start.
    pub engine_failed: Option<String>,
    /// The last call that failed, or a warning, in words.
    pub error: Option<String>,
    /// The configuration the engine started with, or failed to start with;
    /// `None` until the first answer.
    pub config: Option<Config>,
    /// The user's home folder, which paths show as `~`.
    pub home: PathBuf,
    pub sidebar_width: f32,
    pub filter: Filter,
    /// The search field's text; matches names, case-insensitive.
    pub search: String,
    pub selection: BTreeSet<String>,
    /// The visible columns, in order.
    pub columns: Vec<Column>,
    pub sort: Sort,
    /// The order the user dragged the rows into, as hashes; it applies
    /// while `sort.manual` is set.
    pub order: Arc<[String]>,
    pub add: Option<AddView>,
    /// The torrents the delete question is about.
    pub deleting: Option<Vec<String>>,
    pub detail: Option<DetailView>,
    pub settings: Option<SettingsView>,
    /// The log, while its view shows.
    pub log: Option<Arc<[LogLine]>>,
    /// What the last reversible change did, while it can be undone.
    pub toast: Option<String>,
    /// The qBittorrent found on this machine; asked once the engine runs.
    pub import_source: Option<Arc<Source>>,
    /// The import that runs, or how the last one ended.
    pub import: Option<ImportView>,
    pub theme: ThemeChoice,
    pub themes: Arc<ThemeFiles>,
}

impl ViewModel {
    #[must_use]
    pub fn menu(&self) -> menu::AppMenu {
        menu::AppMenu {
            online: self.engine_failed.is_none() && self.snapshot.is_some(),
            all_stopped: self.snapshot.as_deref().is_some_and(Snapshot::all_stopped),
            alt_limits: self
                .snapshot
                .as_deref()
                .is_some_and(|snapshot| snapshot.server.use_alt_speed_limits),
            log_open: self.log.is_some(),
        }
    }

    /// The torrents the list shows: the sidebar's filter and the search,
    /// in the chosen order.
    #[must_use]
    pub fn visible(&self) -> Vec<&Torrent> {
        let Some(snapshot) = &self.snapshot else {
            return Vec::new();
        };
        let needle = self.search.trim().to_lowercase();
        let mut rows: Vec<&Torrent> = snapshot
            .torrents
            .iter()
            .filter(|t| self.shows(t, &needle))
            .collect();
        if self.sort.manual {
            let places: HashMap<&str, usize> = self
                .order
                .iter()
                .enumerate()
                .map(|(place, hash)| (hash.as_str(), place))
                .collect();
            rows.sort_by_key(|t| places.get(t.hash.as_str()).copied().unwrap_or(usize::MAX));
        } else {
            list::sort(&mut rows, self.sort);
        }
        rows
    }

    /// A dialog or a sheet is over the list, which then leaves the keyboard
    /// alone.
    #[must_use]
    pub fn covered(&self) -> bool {
        self.add.is_some()
            || self.detail.is_some()
            || self.settings.is_some()
            || self.deleting.is_some()
    }

    /// `needle` is the search text, trimmed and in lowercase.
    fn shows(&self, torrent: &Torrent, needle: &str) -> bool {
        self.filter.matches(torrent)
            && (needle.is_empty() || torrent.name.to_lowercase().contains(needle))
    }

    #[must_use]
    pub fn torrent(&self, hash: &str) -> Option<&Torrent> {
        self.snapshot
            .as_ref()?
            .torrents
            .iter()
            .find(|t| t.hash == hash)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    Op(Op),
    HideWindow,
    Quit,
    ResizeSidebar(f32),
    SelectFilter(Filter),
    Search(String),
    SetSelection(BTreeSet<String>),
    /// The same column again flips the direction.
    SortBy(Column),
    SetColumns(Vec<Column>),
    /// Puts the dragged rows before or after `target` and keeps that order.
    Reorder {
        hashes: Vec<String>,
        target: String,
        after: bool,
    },
    /// Moves a category and the ones below it under `parent`; empty is the
    /// top level.
    MoveCategory {
        from: String,
        parent: String,
    },
    /// Takes back the change the toast describes.
    Undo,
    OpenAdd,
    Add(AddAction),
    /// A magnet pasted outside any field: opens the add sheet with it.
    AddMagnet(String),
    /// Asks whether to delete the files too.
    AskDelete(Vec<String>),
    CancelDelete,
    ConfirmDelete {
        with_files: bool,
    },
    /// Opens a folder chooser; the answer comes back with the purpose.
    PickFolder(FolderPurpose),
    /// Opens a folder in the file manager.
    OpenFolder(PathBuf),
    ShowDetail(String),
    SelectDetailTab(DetailTab),
    CloseDetail,
    SetAltLimits(bool),
    ToggleLog,
    DismissError,
    OpenSettings,
    CloseSettings,
    SelectSettingsPane(SettingsPane),
    SetTheme(ThemeChoice),
    /// Applies and saves the whole configuration.
    SaveConfig(Box<Config>),
    /// Empty removes the password.
    SetApiPassword(String),
    /// Creates the category or changes its folder.
    SaveCategory {
        name: String,
        folder: Option<PathBuf>,
    },
    RemoveCategory(String),
    /// Imports this qBittorrent `BT_backup` folder.
    Import(PathBuf),
}

/// The whole window.
#[must_use]
pub fn root(ui: &mut Ui, vm: &ViewModel) -> Vec<Action> {
    let palette = theme::palette(ui.ctx());
    let mut actions = sidebar::show(ui, vm);
    if let Some(magnet) = pasted_magnet(ui, vm) {
        actions.push(Action::AddMagnet(magnet));
    }
    actions.extend(toolbar::show(ui, vm));
    if let Some(lines) = &vm.log {
        actions.extend(log::show(ui, lines));
    }
    egui::CentralPanel::default()
        .frame(egui::Frame::new().fill(palette.window))
        .show(ui, |ui| match (&vm.snapshot, &vm.engine_failed) {
            (_, Some(reason)) => {
                if empty_state(
                    ui,
                    Icon::CloudOff,
                    "The torrent engine could not start",
                    Some(reason),
                    Some("Open Settings"),
                ) {
                    actions.push(Action::OpenSettings);
                }
            }
            (None, None) => {
                empty_state(ui, Icon::Plug, "Starting…", None, None);
            }
            (Some(_), None) => actions.extend(list::show(ui, vm)),
        });
    if let Some(detail) = &vm.detail
        && vm.engine_failed.is_none()
        && vm.snapshot.is_some()
    {
        actions.extend(detail::show(ui, vm, detail));
    }
    if let Some(settings) = &vm.settings {
        actions.extend(settings::show(ui, vm, settings));
    }
    if let Some(add) = &vm.add {
        actions.extend(add_sheet::show(ui, vm, add));
    }
    if let Some(hashes) = &vm.deleting {
        actions.extend(delete::show(ui, vm, hashes));
    }
    if let Some(text) = &vm.toast {
        actions.extend(toast::show(ui, text));
    }
    actions
}

/// The magnet of a paste that no field took, while the list is the only
/// thing on screen.
fn pasted_magnet(ui: &Ui, vm: &ViewModel) -> Option<String> {
    let online = vm.snapshot.is_some() && vm.engine_failed.is_none();
    if vm.covered() || !online || ui.ctx().text_edit_focused() {
        return None;
    }
    ui.input(|input| {
        input.events.iter().find_map(|event| match event {
            egui::Event::Paste(text) => {
                let text = text.trim();
                info_hash_of_magnet(text).map(|_| text.to_owned())
            }
            _ => None,
        })
    })
}
