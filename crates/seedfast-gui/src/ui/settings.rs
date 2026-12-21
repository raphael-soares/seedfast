//! The settings window: a list of panes on the left, the chosen pane on the
//! right. Every change sends the whole configuration at once.

use std::borrow::Cow;
use std::net::IpAddr;

use egui::{Context, Id, Key, RichText, Ui};
use seedfast_core::config::Config;
use seedfast_core::import::{ImportReport, Source};

use super::widgets::{
    self, SidebarRow, destructive_button, icon_button, inline_error, inline_field, primary_button,
    secondary_button, setting_row, sidebar_row, toggle,
};
use super::{
    Action, FolderPurpose, ImportView, QBITTORRENT_OPEN, SettingsPane, SettingsView, ViewModel,
    format,
};
use crate::icons::Icon;
use crate::snapshot::Snapshot;
use crate::theme::{self, Palette, ThemeChoice, size, space};

const TITLE: &str = "Settings";
const KB: u64 = 1000;
const CHOOSE: &str = "Choose\u{2026}";
const SPEED_UNIT: &str = "KB/s";
const MINUTES_UNIT: &str = "min";
const ADDRESS_WIDTH: f32 = 140.0;
const SKIP_PATTERNS: &str = "Skip files named";

type LimitSetter = fn(&mut Config, Option<u64>);

const PANES: [(SettingsPane, &str, Icon); 8] = [
    (SettingsPane::General, "General", Icon::Settings),
    (SettingsPane::Appearance, "Appearance", Icon::Palette),
    (SettingsPane::Connection, "Connection", Icon::Globe),
    (SettingsPane::Speed, "Speed", Icon::Gauge),
    (SettingsPane::Seeding, "Seeding", Icon::ArrowUp),
    (SettingsPane::Api, "Radarr and Sonarr", Icon::Server),
    (SettingsPane::Notifications, "Notifications", Icon::Bell),
    (SettingsPane::Import, "Import", Icon::Download),
];

/// What the user has typed and not yet committed. Only one field has focus
/// at a time, so one slot holds the text being edited.
#[derive(Clone, Default)]
struct Drafts {
    field: Option<(&'static str, String)>,
    password: String,
    category: String,
}

fn drafts_id() -> Id {
    Id::new("seedfast-settings-drafts")
}

#[must_use]
pub fn show(ui: &mut Ui, vm: &ViewModel, settings: &SettingsView) -> Vec<Action> {
    let ctx = ui.ctx().clone();
    let mut drafts = ctx
        .data_mut(|data| data.get_temp::<Drafts>(drafts_id()))
        .unwrap_or_default();
    let mut navigation = Vec::new();
    let mut shown = Vec::new();
    let modal_above = vm.add.is_some() || vm.deleting.is_some();
    let close = widgets::dialog(
        &ctx,
        "settings",
        TITLE,
        modal_above,
        |ui| navigation = sidebar(ui, settings),
        |ui| shown = pane(ui, vm, settings, &mut drafts),
    );
    let mut actions = navigation;
    actions.extend(shown);
    forget_or_keep(&ctx, drafts, close);
    if close {
        actions.push(Action::CloseSettings);
    }
    actions
}

fn forget_or_keep(ctx: &Context, drafts: Drafts, close: bool) {
    ctx.data_mut(|data| {
        if close {
            data.remove_temp::<Drafts>(drafts_id());
        } else {
            data.insert_temp(drafts_id(), drafts);
        }
    });
}

fn sidebar(ui: &mut Ui, settings: &SettingsView) -> Vec<Action> {
    let mut actions = Vec::new();
    for (pane, title, icon) in PANES {
        let row = SidebarRow {
            icon: Some(icon),
            title,
            selected: settings.pane == pane,
            ..SidebarRow::default()
        };
        if sidebar_row(ui, &row).clicked() {
            actions.push(Action::SelectSettingsPane(pane));
        }
    }
    actions
}

fn pane(ui: &mut Ui, vm: &ViewModel, settings: &SettingsView, drafts: &mut Drafts) -> Vec<Action> {
    let palette = theme::palette(ui.ctx());
    let title = PANES
        .iter()
        .find(|(pane, ..)| *pane == settings.pane)
        .map_or("", |(_, title, _)| *title);
    ui.label(
        RichText::new(title)
            .font(theme::title3())
            .color(palette.text),
    );
    let mut actions = Vec::new();
    let Some(config) = &vm.config else {
        if settings.pane == SettingsPane::Appearance {
            appearance(ui, vm, &mut actions);
        } else {
            note(
                ui,
                "Settings are available once the torrent engine has started.",
            );
        }
        return actions;
    };
    let mut pane = Pane {
        config,
        snapshot: vm.snapshot.as_deref(),
        drafts,
        actions: &mut actions,
    };
    match settings.pane {
        SettingsPane::General => pane.general(ui),
        SettingsPane::Appearance => appearance(ui, vm, pane.actions),
        SettingsPane::Connection => pane.connection(ui),
        SettingsPane::Speed => pane.speed(ui),
        SettingsPane::Seeding => pane.seeding(ui),
        SettingsPane::Api => pane.api(ui, settings.api_password_saved),
        SettingsPane::Notifications => pane.notifications(ui),
        SettingsPane::Import => {
            pane.import(ui, vm.import_source.as_deref(), vm.import.as_ref());
        }
    }
    actions
}

fn note(ui: &mut Ui, text: &str) {
    let palette = theme::palette(ui.ctx());
    ui.label(
        RichText::new(text)
            .font(theme::callout())
            .color(palette.secondary),
    );
}

fn appearance(ui: &mut Ui, vm: &ViewModel, actions: &mut Vec<Action>) {
    const BUILT_IN: [ThemeChoice; 3] = [ThemeChoice::System, ThemeChoice::Light, ThemeChoice::Dark];
    let files = &vm.themes.names;
    // A named theme whose file is gone draws as System, so it reads as System.
    let current = match &vm.theme {
        ThemeChoice::Named(file) if !files.contains(file) => &ThemeChoice::System,
        choice => choice,
    };
    let shown = theme_label(current);
    setting_row(ui, "Theme", None, |ui| {
        let combo = egui::ComboBox::from_id_salt("settings-theme")
            .selected_text(shown.as_ref())
            .width(size::SETTING_COMBO)
            .show_ui(ui, |ui| {
                let named = files.iter().cloned().map(ThemeChoice::Named);
                for choice in BUILT_IN.into_iter().chain(named) {
                    let selected = choice == *current;
                    let label = ui.selectable_label(selected, theme_label(&choice));
                    if label.clicked() && !selected {
                        actions.push(Action::SetTheme(choice));
                    }
                }
            });
        combo.response.widget_info(|| {
            let mut info = egui::WidgetInfo::new(egui::WidgetType::ComboBox);
            info.label = Some("Theme".to_owned());
            info.current_text_value = Some(shown.to_string());
            info
        });
    });
    for error in &vm.themes.errors {
        inline_error(ui, error);
    }
}

fn theme_label(choice: &ThemeChoice) -> Cow<'_, str> {
    let file = match choice {
        ThemeChoice::System => return Cow::Borrowed("System"),
        ThemeChoice::Light => return Cow::Borrowed("Light"),
        ThemeChoice::Dark => return Cow::Borrowed("Dark"),
        ThemeChoice::Named(file) => file,
    };
    let name = theme::display_name(file);
    let mut letters = name.chars();
    match letters.next() {
        Some(first) if first.is_lowercase() => {
            Cow::Owned(first.to_uppercase().chain(letters).collect())
        }
        _ => Cow::Borrowed(name),
    }
}

fn heading(ui: &mut Ui, text: &str) {
    let palette = theme::palette(ui.ctx());
    ui.add_space(space::S);
    ui.label(
        RichText::new(text)
            .font(theme::headline())
            .color(palette.text),
    );
}

/// A number or text field of a setting row, with the unit that follows it.
struct Field<'a> {
    label: &'static str,
    caption: Option<&'a str>,
    unit: &'a str,
    hint: &'a str,
    width: f32,
}

impl<'a> Field<'a> {
    fn new(label: &'static str, unit: &'a str, hint: &'a str) -> Self {
        Self {
            label,
            caption: None,
            unit,
            hint,
            width: size::SETTING_FIELD,
        }
    }

    fn caption(mut self, caption: &'a str) -> Self {
        self.caption = Some(caption);
        self
    }

    fn width(mut self, width: f32) -> Self {
        self.width = width;
        self
    }
}

struct Pane<'a> {
    config: &'a Config,
    snapshot: Option<&'a Snapshot>,
    drafts: &'a mut Drafts,
    actions: &'a mut Vec<Action>,
}

impl Pane<'_> {
    fn save(&mut self, change: impl FnOnce(&mut Config)) {
        let mut next = self.config.clone();
        change(&mut next);
        if next != *self.config {
            self.actions.push(Action::SaveConfig(Box::new(next)));
        }
    }

    fn switch_row(
        &mut self,
        ui: &mut Ui,
        label: &str,
        caption: Option<&str>,
        current: bool,
        change: impl FnOnce(&mut Config, bool),
    ) {
        let mut on = current;
        let changed = setting_row(ui, label, caption, |ui| {
            toggle(ui, &mut on, label).changed()
        });
        if changed {
            self.save(|config| change(config, on));
        }
    }

    /// The text of the field when the user commits it (Enter or leaving the
    /// field); `current` is shown until then.
    fn field(&mut self, ui: &mut Ui, field: &Field<'_>, current: String) -> Option<String> {
        let mut text = match &self.drafts.field {
            Some((label, draft)) if *label == field.label => draft.clone(),
            _ => current,
        };
        let palette = theme::palette(ui.ctx());
        let response = setting_row(ui, field.label, field.caption, |ui| {
            ui.allocate_ui_with_layout(
                egui::vec2(size::SETTING_UNIT, size::CONTROL_HEIGHT),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.label(
                        RichText::new(field.unit)
                            .font(theme::body())
                            .color(palette.secondary),
                    );
                },
            );
            inline_field(ui, field.label, &mut text, field.hint, field.width)
        });
        if response.changed() {
            self.drafts.field = Some((field.label, text.clone()));
        }
        if response.lost_focus() {
            if self
                .drafts
                .field
                .as_ref()
                .is_some_and(|(label, _)| *label == field.label)
            {
                self.drafts.field = None;
            }
            return Some(text.trim().to_owned());
        }
        None
    }

    fn port_row(&mut self, ui: &mut Ui, field: &Field<'_>, current: u16) -> Option<u16> {
        let text = self.field(ui, field, current.to_string())?;
        text.parse().ok().filter(|port| *port != 0)
    }

    fn general(&mut self, ui: &mut Ui) {
        let config = self.config;
        let download_dir = &config.engine.download_dir;
        let shown = if download_dir.as_os_str().is_empty() {
            self.snapshot
                .map(|snapshot| snapshot.default_dir.clone())
                .unwrap_or_default()
        } else {
            download_dir.clone()
        };
        let caption = shown.display().to_string();
        setting_row(ui, "Download folder", Some(&caption), |ui| {
            if secondary_button(ui, CHOOSE).clicked() {
                self.actions
                    .push(Action::PickFolder(FolderPurpose::DownloadDir));
            }
            if !download_dir.as_os_str().is_empty() && secondary_button(ui, "Use Default").clicked()
            {
                self.save(|config| config.engine.download_dir.clear());
            }
        });
        self.torrent_copies(ui);
        self.skip_patterns(ui);
        self.categories(ui);
    }

    fn torrent_copies(&mut self, ui: &mut Ui) {
        let folder = &self.config.adding.torrent_copy_dir;
        let on = !folder.as_os_str().is_empty();
        let caption = if on {
            folder.display().to_string()
        } else {
            "Saves the .torrent file of everything you add to this folder.".to_owned()
        };
        setting_row(ui, "Torrent copies", Some(&caption), |ui| {
            if secondary_button(ui, CHOOSE).clicked() {
                self.actions
                    .push(Action::PickFolder(FolderPurpose::TorrentCopies));
            }
            if on && secondary_button(ui, "Turn Off").clicked() {
                self.save(|config| config.adding.torrent_copy_dir.clear());
            }
        });
    }

    fn skip_patterns(&mut self, ui: &mut Ui) {
        ui.add_space(space::S);
        let mut text = match &self.drafts.field {
            Some((label, draft)) if *label == SKIP_PATTERNS => draft.clone(),
            _ => self.config.adding.skip_patterns.join("\n"),
        };
        let response = widgets::text_area(ui, SKIP_PATTERNS, &mut text, 3, "*.scr");
        note(
            ui,
            "Files matching these patterns are not downloaded. One pattern per line, like *.scr.",
        );
        if response.changed() {
            self.drafts.field = Some((SKIP_PATTERNS, text.clone()));
        }
        if response.lost_focus() {
            self.drafts.field = None;
            let patterns: Vec<String> = text
                .lines()
                .map(str::trim)
                .filter(|line| !line.is_empty())
                .map(str::to_owned)
                .collect();
            self.save(|config| config.adding.skip_patterns = patterns);
        }
    }

    fn categories(&mut self, ui: &mut Ui) {
        heading(ui, "Categories");
        note(
            ui,
            "A category can keep its torrents in a folder of its own.",
        );
        let folders = self
            .snapshot
            .map(|snapshot| snapshot.category_folders.as_slice())
            .unwrap_or_default();
        for (name, folder) in folders {
            let caption = folder.as_deref().map_or_else(
                || "Uses the download folder".to_owned(),
                |folder| folder.display().to_string(),
            );
            setting_row(ui, name, Some(&caption), |ui| {
                if icon_button(ui, Icon::Trash, &format!("Remove {name}")).clicked() {
                    self.actions.push(Action::RemoveCategory(name.clone()));
                }
                if icon_button(ui, Icon::FolderOpen, &format!("Choose folder for {name}")).clicked()
                {
                    self.actions
                        .push(Action::PickFolder(FolderPurpose::CategoryFolder(
                            name.clone(),
                        )));
                }
            });
        }
        self.add_category(ui);
    }

    fn add_category(&mut self, ui: &mut Ui) {
        let mut entered = false;
        let mut add = false;
        setting_row(ui, "New category", None, |ui| {
            let empty = self.drafts.category.trim().is_empty();
            ui.add_enabled_ui(!empty, |ui| {
                add = primary_button(ui, "Add").clicked();
            });
            let response = inline_field(
                ui,
                "Category name",
                &mut self.drafts.category,
                "Name",
                size::SETTING_COMBO,
            );
            entered = response.lost_focus() && ui.input(|input| input.key_pressed(Key::Enter));
        });
        let name = self.drafts.category.trim().to_owned();
        if (add || entered) && !name.is_empty() {
            self.actions
                .push(Action::SaveCategory { name, folder: None });
            self.drafts.category.clear();
        }
    }

    fn connection(&mut self, ui: &mut Ui) {
        let config = self.config;
        let field = Field::new("Listen port", "", "")
            .caption("Incoming connections from peers use this port.");
        if let Some(port) = self.port_row(ui, &field, config.engine.listen_port) {
            self.save(|config| config.engine.listen_port = port);
        }
        self.switch_row(
            ui,
            "DHT",
            Some("Finds peers without a tracker."),
            config.engine.dht,
            |config, on| config.engine.dht = on,
        );
        self.switch_row(
            ui,
            "UPnP",
            Some("Asks the router to open the listen port."),
            config.engine.upnp,
            |config, on| config.engine.upnp = on,
        );
        self.switch_row(
            ui,
            "Local peer discovery",
            Some("Finds peers on the same network."),
            config.engine.lsd,
            |config, on| config.engine.lsd = on,
        );
        let field = Field::new("Tracker list", "", "Off")
            .caption("Adds the trackers from this address to new public torrents.")
            .width(size::SETTING_COMBO);
        if let Some(url) = self.field(ui, &field, config.adding.tracker_list_url.clone()) {
            self.save(|config| config.adding.tracker_list_url = url);
        }
    }

    fn speed(&mut self, ui: &mut Ui) {
        let config = self.config;
        let limits = config.limits;
        note(ui, "Leave a limit empty for no limit.");
        let rows: [(&'static str, Option<u64>, LimitSetter); 4] = [
            ("Download limit", limits.down, |config, limit| {
                config.limits.down = limit;
            }),
            ("Upload limit", limits.up, |config, limit| {
                config.limits.up = limit;
            }),
            (
                "Alternative download limit",
                limits.alt_down,
                |config, limit| {
                    config.limits.alt_down = limit;
                },
            ),
            (
                "Alternative upload limit",
                limits.alt_up,
                |config, limit| {
                    config.limits.alt_up = limit;
                },
            ),
        ];
        for (index, (label, current, apply)) in rows.into_iter().enumerate() {
            if index == 2 {
                heading(ui, "Alternative limits");
                self.switch_row(
                    ui,
                    "Use alternative limits",
                    Some("Switches from the limits above to these."),
                    limits.alt_on,
                    |config, on| config.limits.alt_on = on,
                );
            }
            let field = Field::new(label, SPEED_UNIT, "Unlimited");
            if let Some(text) = self.field(ui, &field, limit_text(current))
                && let Ok(limit) = parse_limit(&text)
            {
                self.save(|config| apply(config, limit));
            }
        }
    }

    fn seeding(&mut self, ui: &mut Ui) {
        let config = self.config;
        note(
            ui,
            "A finished torrent stops when it reaches either goal. Leave a goal empty to keep seeding.",
        );
        let ratio = config.goals.ratio.map(|ratio| ratio.to_string());
        let field = Field::new("Share ratio", "", "Off");
        if let Some(text) = self.field(ui, &field, ratio.unwrap_or_default()) {
            let goal = if text.is_empty() {
                Some(None)
            } else {
                text.parse::<f64>()
                    .ok()
                    .filter(|ratio| ratio.is_finite())
                    .map(|ratio| (ratio > 0.0).then_some(ratio))
            };
            if let Some(goal) = goal {
                self.save(|config| config.goals.ratio = goal);
            }
        }
        let minutes = config
            .goals
            .seeding_minutes
            .map(|minutes| minutes.to_string());
        let field = Field::new("Seeding time", MINUTES_UNIT, "Off");
        if let Some(text) = self.field(ui, &field, minutes.unwrap_or_default()) {
            let goal = if text.is_empty() {
                Some(None)
            } else {
                text.parse::<u32>()
                    .ok()
                    .map(|minutes| (minutes > 0).then_some(minutes))
            };
            if let Some(goal) = goal {
                self.save(|config| config.goals.seeding_minutes = goal);
            }
        }
    }

    fn api(&mut self, ui: &mut Ui, password_saved: bool) {
        let config = self.config;
        let api = &config.api;
        self.switch_row(
            ui,
            "Enable API",
            Some("Lets Radarr and Sonarr use Seedfast as a qBittorrent download client."),
            api.enabled,
            |config, on| config.api.enabled = on,
        );
        let field = Field::new("Address", "", "127.0.0.1").width(ADDRESS_WIDTH);
        if let Some(text) = self.field(ui, &field, api.bind.to_string())
            && let Ok(bind) = text.parse::<IpAddr>()
        {
            self.save(|config| config.api.bind = bind);
        }
        let field = Field::new("Port", "", "");
        if let Some(port) = self.port_row(ui, &field, api.port) {
            self.save(|config| config.api.port = port);
        }
        let field = Field::new("Username", "", "").width(ADDRESS_WIDTH);
        if let Some(username) = self.field(ui, &field, api.username.clone())
            && !username.is_empty()
        {
            self.save(|config| config.api.username = username);
        }
        self.password(ui, password_saved);
    }

    fn password(&mut self, ui: &mut Ui, saved: bool) {
        heading(ui, "Password");
        note(
            ui,
            if saved {
                "A password is saved in the keyring."
            } else {
                "No password is set. Radarr and Sonarr need one to sign in."
            },
        );
        let response = widgets::secret_field(ui, "New password", &mut self.drafts.password);
        let entered = response.lost_focus() && ui.input(|input| input.key_pressed(Key::Enter));
        let empty = self.drafts.password.is_empty();
        let mut set = false;
        ui.horizontal(|ui| {
            ui.add_enabled_ui(!empty, |ui| {
                set = primary_button(ui, "Set Password").clicked();
            });
            if saved && destructive_button(ui, "Remove Password").clicked() {
                self.actions.push(Action::SetApiPassword(String::new()));
            }
        });
        if (set || entered) && !empty {
            let password = std::mem::take(&mut self.drafts.password);
            self.actions.push(Action::SetApiPassword(password));
        }
    }

    fn notifications(&mut self, ui: &mut Ui) {
        let config = self.config;
        let field = Field::new("Stalled after", MINUTES_UNIT, "30")
            .caption("A download with no progress for this long raises an alert.");
        if let Some(text) = self.field(ui, &field, config.notifications.stall_minutes.to_string())
            && let Ok(minutes) = text.parse::<u32>()
            && minutes > 0
        {
            self.save(|config| config.notifications.stall_minutes = minutes);
        }
    }

    fn import(&mut self, ui: &mut Ui, source: Option<&Source>, import: Option<&ImportView>) {
        let running = matches!(import, Some(ImportView::Running));
        if let Some(source) = source {
            setting_row(
                ui,
                "qBittorrent",
                Some(&format::import_summary(source)),
                |ui| {
                    ui.add_enabled_ui(!running, |ui| {
                        if primary_button(ui, "Import Now").clicked() {
                            self.actions.push(Action::Import(source.bt_backup.clone()));
                        }
                    });
                },
            );
            if source.running {
                ui.add_space(space::S);
                widgets::warning_row(ui, QBITTORRENT_OPEN);
                ui.add_space(space::S);
            }
        }
        setting_row(
            ui,
            if source.is_some() {
                "Another folder"
            } else {
                "From qBittorrent"
            },
            Some("Choose a BT_backup folder to bring over its torrents, categories and tags."),
            |ui| {
                ui.add_enabled_ui(!running, |ui| {
                    if secondary_button(ui, CHOOSE).clicked() {
                        self.actions.push(Action::PickFolder(FolderPurpose::Import));
                    }
                });
            },
        );
        let palette = theme::palette(ui.ctx());
        match import {
            None => {}
            Some(ImportView::Running) => {
                ui.horizontal(|ui| {
                    ui.add(egui::Spinner::new().size(14.0).color(palette.dim));
                    note(ui, "Importing\u{2026}");
                });
            }
            Some(ImportView::Done(report)) => report_lines(ui, &palette, report),
            Some(ImportView::Failed(reason)) => {
                inline_error(ui, reason);
            }
        }
    }
}

fn report_lines(ui: &mut Ui, palette: &Palette, report: &ImportReport) {
    let categories = (report.categories_added > 0).then(|| {
        format::counted(
            report.categories_added,
            "category added",
            "categories added",
        )
    });
    let lines = [
        format!("{} added", report.added.len()),
        format!("{} already known", report.skipped_known.len()),
        format!("{} failed", report.failed.len()),
    ];
    for text in lines.into_iter().chain(categories) {
        ui.label(RichText::new(text).font(theme::body()).color(palette.text));
    }
    for (hash, reason) in &report.failed {
        let short = hash.get(..8).unwrap_or(hash);
        ui.label(
            RichText::new(format!("{short}: {reason}"))
                .font(theme::callout())
                .color(palette.danger),
        );
    }
}

fn limit_text(limit: Option<u64>) -> String {
    limit
        .map(|bytes| (bytes / KB).to_string())
        .unwrap_or_default()
}

/// Empty text and 0 are no limit; text that is not a number is an error.
fn parse_limit(text: &str) -> Result<Option<u64>, std::num::ParseIntError> {
    if text.is_empty() {
        return Ok(None);
    }
    let kilobytes = text.parse::<u64>()?;
    Ok((kilobytes > 0).then(|| kilobytes.saturating_mul(KB)))
}
