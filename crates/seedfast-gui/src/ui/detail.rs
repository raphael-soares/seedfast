//! One torrent in full, as a modal: facts, files, trackers, peers and where
//! the data lives.

use egui::{
    Align, Key, Label, Layout, Margin, Modifiers, RichText, ScrollArea, Sense, Stroke, Ui, Vec2,
};
use jiff::Timestamp;
use jiff::tz::TimeZone;
use seedfast_core::engine::{FileEntry, Peer};
use seedfast_core::model::{CategoryNode, Torrent};

use super::format;
use super::widgets::{
    DialogFrame, SidebarRow, dialog_with_header, empty_state, header_row, inline_error, list_row,
    progress_bar, secondary_button, sidebar_row,
};
use super::{Action, DetailTab, DetailView, FolderPurpose, ViewModel};
use crate::backend::Op;
use crate::icons::{Icon, state_icon};
use crate::snapshot::DetailData;
use crate::theme::{self, Palette, radius, size, space};

const TABS: [(DetailTab, Icon, &str); 5] = [
    (DetailTab::General, Icon::Info, "General"),
    (DetailTab::Files, Icon::File, "Files"),
    (DetailTab::Trackers, Icon::RadioTower, "Trackers"),
    (DetailTab::Peers, Icon::Users, "Peers"),
    (DetailTab::Options, Icon::Sliders, "Options"),
];
const MAX_SIZE: Vec2 = Vec2::new(920.0, 600.0);
const HEADER_TOP: f32 = 6.0;
const HEADER_ROW: f32 = 46.0;
const HEADER_ICON: f32 = 20.0;
const HEADER_BAR_GAP: f32 = 8.0;
const HEADER_WITH_BAR: f32 = HEADER_TOP + HEADER_ROW + HEADER_BAR_GAP + 6.0 + 8.0;
const HEADER_WITHOUT_BAR: f32 = HEADER_TOP + HEADER_ROW + 8.0;
const CARD_ROW: f32 = 34.0;
const CARD_PAD: Margin = Margin::symmetric(12, 8);
const STAT_COUNT: usize = 4;
const COMBO_WIDTH: f32 = size::SETTING_COMBO;
const ROW_HEIGHT: f32 = 36.0;
const PIECES_HEIGHT: f32 = 8.0;
const PERCENT_WIDTH: f32 = 56.0;
const SIZE_WIDTH: f32 = 84.0;
const UNCATEGORIZED: &str = "Uncategorized";

#[must_use]
pub fn show(ui: &mut Ui, vm: &ViewModel, detail: &DetailView) -> Vec<Action> {
    let ctx = ui.ctx().clone();
    let torrent = vm.torrent(&detail.hash);
    let modal_above = vm.add.is_some() || vm.deleting.is_some();
    let data = detail
        .data
        .as_deref()
        .filter(|data| data.hash == detail.hash);
    let frame = DialogFrame {
        max_size: MAX_SIZE,
        header_height: if torrent.is_some_and(|t| t.progress < 1.0) {
            HEADER_WITH_BAR
        } else {
            HEADER_WITHOUT_BAR
        },
        body_scrolls: false,
    };
    let mut navigation = Vec::new();
    let mut shown = Vec::new();
    let close = dialog_with_header(
        &ctx,
        "torrent-detail",
        &frame,
        modal_above,
        |ui| header(ui, torrent),
        |ui| {
            if let Some(torrent) = torrent {
                navigation = sidebar(ui, torrent, detail.tab);
            }
        },
        |ui| shown = body(ui, vm, torrent, data, detail.tab),
    );
    let mut actions = navigation;
    actions.extend(shown);
    if close {
        actions.push(Action::CloseDetail);
    } else if torrent.is_some() && !modal_above {
        actions.extend(step(&ctx, vm, &detail.hash));
    }
    actions
}

/// `ArrowDown` and `ArrowUp` move to the next and the previous torrent of the
/// list, unless a text field or a popup has the keys.
fn step(ctx: &egui::Context, vm: &ViewModel, hash: &str) -> Option<Action> {
    if ctx.egui_wants_keyboard_input() || egui::Popup::is_any_open(ctx) {
        return None;
    }
    let (down, up) = ctx.input_mut(|input| {
        (
            input.consume_key(Modifiers::NONE, Key::ArrowDown),
            input.consume_key(Modifiers::NONE, Key::ArrowUp),
        )
    });
    let rows = vm.visible();
    let here = rows.iter().position(|torrent| torrent.hash == hash)?;
    let there = if down {
        here.checked_add(1)?
    } else if up {
        here.checked_sub(1)?
    } else {
        return None;
    };
    rows.get(there)
        .map(|torrent| Action::ShowDetail(torrent.hash.clone()))
}

fn header(ui: &mut Ui, torrent: Option<&Torrent>) -> bool {
    let Some(torrent) = torrent else {
        ui.add_space(HEADER_TOP);
        return header_row(ui, HEADER_ROW, |_| {});
    };
    let palette = theme::palette(ui.ctx());
    let tint = theme::tone(&palette, theme::state_tone(torrent.state));
    ui.spacing_mut().item_spacing.y = 0.0;
    ui.add_space(HEADER_TOP);
    let close = header_row(ui, HEADER_ROW, |ui| {
        ui.spacing_mut().item_spacing.x = space::M;
        ui.add(state_icon(torrent.state).image(tint, HEADER_ICON));
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            ui.add(
                Label::new(
                    RichText::new(&torrent.name)
                        .font(theme::headline())
                        .color(palette.text),
                )
                .truncate(),
            )
            .on_hover_text(&torrent.name);
            ui.add(
                Label::new(
                    RichText::new(format!("{} · {}", torrent.state.label(), summary(torrent)))
                        .font(theme::callout())
                        .color(palette.secondary),
                )
                .truncate(),
            );
        });
    });
    if torrent.progress < 1.0 {
        ui.add_space(HEADER_BAR_GAP);
        progress_bar(ui, "Download progress", Some(fraction(torrent.progress)));
    }
    close
}

fn summary(torrent: &Torrent) -> String {
    let mut parts = Vec::new();
    if torrent.progress < 1.0 {
        parts.push(format!(
            "{} of {}",
            format::bytes(torrent.completed),
            format::bytes(torrent.size)
        ));
        if torrent.dlspeed > 0 {
            parts.push(format::speed(torrent.dlspeed));
        }
        if let Some(eta) = torrent.eta {
            parts.push(format!("{} left", format::eta(eta)));
        }
    } else {
        parts.push(format::bytes(torrent.size));
        if torrent.upspeed > 0 {
            parts.push(format!("{} up", format::speed(torrent.upspeed)));
        }
    }
    parts.join(" · ")
}

fn sidebar(ui: &mut Ui, torrent: &Torrent, tab: DetailTab) -> Vec<Action> {
    let palette = theme::palette(ui.ctx());
    let mut actions = Vec::new();
    for (this, icon, title) in TABS {
        let row = SidebarRow {
            icon: Some(icon),
            title,
            selected: tab == this,
            ..SidebarRow::default()
        };
        if sidebar_row(ui, &row).clicked() {
            actions.push(Action::SelectDetailTab(this));
        }
    }
    ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
        let hashes = vec![torrent.hash.clone()];
        let remove = SidebarRow {
            icon: Some(Icon::Trash),
            title: "Remove",
            danger: true,
            ..SidebarRow::default()
        };
        if sidebar_row(ui, &remove).clicked() {
            actions.push(Action::AskDelete(hashes.clone()));
        }
        let folder = SidebarRow {
            icon: Some(Icon::FolderOpen),
            title: "Open Folder",
            ..SidebarRow::default()
        };
        if sidebar_row(ui, &folder).clicked() {
            let path = if torrent.content_path.is_dir() {
                torrent.content_path.clone()
            } else {
                torrent.save_path.clone()
            };
            actions.push(Action::OpenFolder(path));
        }
        let (icon, title, op) = if torrent.state.is_stopped() {
            (Icon::Play, "Start", Op::Start(hashes))
        } else {
            (Icon::Square, "Stop", Op::Stop(hashes))
        };
        let toggle = SidebarRow {
            icon: Some(icon),
            title,
            ..SidebarRow::default()
        };
        if sidebar_row(ui, &toggle).clicked() {
            actions.push(Action::Op(op));
        }
        ui.add_space(space::XS);
        let (line, _) =
            ui.allocate_exact_size(Vec2::new(ui.available_width(), 1.0), Sense::hover());
        ui.painter().hline(
            line.x_range(),
            line.center().y,
            Stroke::new(1.0, palette.outline),
        );
    });
    actions
}

fn body(
    ui: &mut Ui,
    vm: &ViewModel,
    torrent: Option<&Torrent>,
    data: Option<&DetailData>,
    tab: DetailTab,
) -> Vec<Action> {
    let mut actions = Vec::new();
    let Some(torrent) = torrent else {
        empty_state(
            ui,
            Icon::Inbox,
            "This torrent is no longer in the list",
            None,
            None,
        );
        return actions;
    };
    match tab {
        DetailTab::General => general(ui, torrent, data),
        DetailTab::Files => files(ui, torrent, data, &mut actions),
        DetailTab::Trackers => trackers(ui, data),
        DetailTab::Peers => peers(ui, data),
        DetailTab::Options => options(ui, vm, torrent, &mut actions),
    }
    actions
}

fn loading(ui: &mut Ui) {
    ui.horizontal(|ui| {
        ui.add(egui::Spinner::new());
        ui.label(
            RichText::new("Loading…")
                .font(theme::callout())
                .color(theme::palette(ui.ctx()).secondary),
        );
    });
}

struct Card<'a> {
    ui: &'a mut Ui,
    first: bool,
}

impl Card<'_> {
    /// `label` at the start and whatever `value` draws at the end, which
    /// takes the width the label leaves.
    fn row(&mut self, label: &str, value: impl FnOnce(&mut Ui)) {
        let palette = theme::palette(self.ui.ctx());
        let first = std::mem::replace(&mut self.first, false);
        let width = self.ui.available_width();
        let rect = self
            .ui
            .allocate_ui_with_layout(
                Vec2::new(width, CARD_ROW),
                Layout::left_to_right(Align::Center),
                |ui| {
                    ui.add_space(space::M);
                    ui.label(
                        RichText::new(label)
                            .font(theme::body())
                            .color(palette.secondary),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.add_space(space::M);
                        value(ui);
                    });
                },
            )
            .response
            .rect;
        if !first {
            self.ui.painter().hline(
                rect.x_range(),
                rect.top(),
                Stroke::new(1.0, palette.outline),
            );
        }
    }

    fn text(&mut self, label: &str, value: &str) {
        let palette = theme::palette(self.ui.ctx());
        self.row(label, |ui| {
            ui.add(
                Label::new(RichText::new(value).font(theme::body()).color(palette.text)).truncate(),
            )
            .on_hover_text(value);
        });
    }
}

fn card_frame(palette: &Palette) -> egui::Frame {
    egui::Frame::new()
        .fill(palette.panel)
        .stroke(Stroke::new(1.0, palette.outline))
        .corner_radius(radius::CARD)
}

fn card(ui: &mut Ui, rows: impl FnOnce(&mut Card<'_>)) {
    let palette = theme::palette(ui.ctx());
    card_frame(&palette).show(ui, |ui| {
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        ui.set_width(ui.available_width());
        rows(&mut Card { ui, first: true });
    });
}

fn stats(ui: &mut Ui, cards: [(&str, String); STAT_COUNT]) {
    let palette = theme::palette(ui.ctx());
    let gap = space::S;
    #[allow(clippy::cast_precision_loss)] // a count of four
    let width = (ui.available_width() - gap * (STAT_COUNT - 1) as f32) / STAT_COUNT as f32;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = gap;
        for (label, value) in cards {
            card_frame(&palette).inner_margin(CARD_PAD).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                let inner = width - f32::from(CARD_PAD.left) - f32::from(CARD_PAD.right) - 2.0;
                ui.set_width(inner.max(0.0));
                ui.vertical(|ui| {
                    ui.add(
                        Label::new(
                            RichText::new(&value)
                                .font(theme::title3())
                                .color(palette.text),
                        )
                        .truncate(),
                    )
                    .on_hover_text(&value);
                    ui.label(
                        RichText::new(label)
                            .font(theme::subheadline())
                            .color(palette.dim),
                    );
                });
            });
        }
    });
}

fn more_id() -> egui::Id {
    egui::Id::new("seedfast-detail-more")
}

fn general(ui: &mut Ui, torrent: &Torrent, data: Option<&DetailData>) {
    let palette = theme::palette(ui.ctx());
    let incomplete = torrent.progress < 1.0;
    let more = ui
        .data(|data| data.get_temp::<bool>(more_id()))
        .unwrap_or(false);
    ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            if let Some(error) = &torrent.error {
                inline_error(ui, error);
            }
            let last = if incomplete {
                (
                    "Time left",
                    torrent
                        .eta
                        .map_or_else(|| "Unknown".to_owned(), format::eta),
                )
            } else {
                ("Seeding for", format::duration(torrent.seeding_time))
            };
            stats(
                ui,
                [
                    ("Downloaded", format::bytes(torrent.downloaded)),
                    ("Uploaded", format::bytes(torrent.uploaded)),
                    ("Ratio", format!("{:.2}", torrent.ratio)),
                    last,
                ],
            );
            if incomplete {
                match data {
                    Some(data) => pieces_bar(ui, &data.pieces),
                    None => loading(ui),
                }
            }
            card(ui, |card| {
                card.text("Category", none_if_empty(&torrent.category));
                card.text("Tags", none_if_empty(&torrent.tags.join(", ")));
                card.text("Save path", &torrent.save_path.display().to_string());
                card.text("Added", &date(torrent.added_on));
            });
            let toggle = ui.add(
                Label::new(
                    RichText::new(if more { "Show less" } else { "Show more" })
                        .font(theme::callout())
                        .color(palette.accent),
                )
                .sense(Sense::click()),
            );
            toggle.widget_info(|| {
                egui::WidgetInfo::labeled(
                    egui::WidgetType::Button,
                    true,
                    if more { "Show less" } else { "Show more" },
                )
            });
            if toggle
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .clicked()
            {
                ui.data_mut(|data| data.insert_temp(more_id(), !more));
            }
            if more {
                card(ui, |card| more_rows(card, torrent, data, &palette));
            }
            ui.add_space(space::L);
        });
}

fn more_rows(card: &mut Card<'_>, torrent: &Torrent, data: Option<&DetailData>, palette: &Palette) {
    let completed = torrent
        .completion_on
        .map_or_else(|| "Not yet".to_owned(), date);
    card.text("Completed", &completed);
    let pieces = data.map_or_else(
        || "Loading…".to_owned(),
        |data| {
            let have = data.pieces.iter().filter(|piece| **piece).count();
            format!("{have} of {}", data.pieces.len())
        },
    );
    card.text("Pieces", &pieces);
    card.text("Size", &format::bytes(torrent.size));
    card.text(
        "Connected",
        &format!(
            "{} seeds, {} other peers",
            torrent.num_seeds, torrent.num_leechs
        ),
    );
    card.text("Content path", &torrent.content_path.display().to_string());
    card.row("Info hash", |ui| {
        let response = ui.add(
            Label::new(
                RichText::new(&torrent.hash)
                    .font(theme::monospace())
                    .color(palette.text),
            )
            .truncate()
            .sense(Sense::click()),
        );
        if response.clicked() {
            ui.ctx().copy_text(torrent.hash.clone());
        }
        response.on_hover_text("Click to copy");
    });
}

fn options(ui: &mut Ui, vm: &ViewModel, torrent: &Torrent, actions: &mut Vec<Action>) {
    let palette = theme::palette(ui.ctx());
    ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.label(
                RichText::new("Organize")
                    .font(theme::title3())
                    .color(palette.text),
            );
            card(ui, |card| {
                card.row("Category", |ui| {
                    category_combo(ui, vm, torrent, actions);
                });
                card.text("Tags", none_if_empty(&torrent.tags.join(", ")));
                card.row("Save path", |ui| {
                    if secondary_button(ui, "Move Data…").clicked() {
                        actions.push(Action::PickFolder(FolderPurpose::Move(vec![
                            torrent.hash.clone(),
                        ])));
                    }
                    let path = torrent.save_path.display().to_string();
                    ui.add(
                        Label::new(RichText::new(&path).font(theme::body()).color(palette.text))
                            .truncate(),
                    )
                    .on_hover_text(&path);
                });
            });
        });
}

fn category_combo(ui: &mut Ui, vm: &ViewModel, torrent: &Torrent, actions: &mut Vec<Action>) {
    let mut paths = vec![""];
    if let Some(snapshot) = &vm.snapshot {
        flatten(&snapshot.categories, &mut paths);
    }
    let shown = if torrent.category.is_empty() {
        UNCATEGORIZED
    } else {
        torrent.category.as_str()
    };
    let combo = egui::ComboBox::from_id_salt("detail-category")
        .selected_text(shown)
        .width(COMBO_WIDTH)
        .show_ui(ui, |ui| {
            for path in paths {
                let label = if path.is_empty() { UNCATEGORIZED } else { path };
                let selected = path == torrent.category;
                if ui.selectable_label(selected, label).clicked() && !selected {
                    actions.push(Action::Op(Op::SetCategory {
                        hashes: vec![torrent.hash.clone()],
                        category: path.to_owned(),
                    }));
                }
            }
        });
    combo.response.widget_info(|| {
        let mut info = egui::WidgetInfo::new(egui::WidgetType::ComboBox);
        info.label = Some("Category".to_owned());
        info.current_text_value = Some(shown.to_owned());
        info
    });
}

fn flatten<'a>(nodes: &'a [CategoryNode], out: &mut Vec<&'a str>) {
    for node in nodes {
        out.push(&node.path);
        flatten(&node.children, out);
    }
}

fn pieces_bar(ui: &mut Ui, pieces: &[bool]) {
    let palette = theme::palette(ui.ctx());
    let (rect, response) = ui.allocate_exact_size(
        Vec2::new(ui.available_width(), PIECES_HEIGHT),
        Sense::hover(),
    );
    let have = pieces.iter().filter(|piece| **piece).count();
    response.widget_info(|| {
        let mut info = egui::WidgetInfo::labeled(
            egui::WidgetType::ProgressIndicator,
            ui.is_enabled(),
            "Pieces on disk",
        );
        info.value = Some(if pieces.is_empty() {
            0.0
        } else {
            have_percent(have, pieces.len())
        });
        info
    });
    if !ui.is_rect_visible(rect) {
        return;
    }
    let painter = ui.painter();
    painter.rect_filled(rect, 0.0, palette.surface_active);
    let per_point = ui.pixels_per_point();
    let columns = pixel_columns(rect.width(), per_point);
    let shares = downsample(pieces, columns);
    let column_width = 1.0 / per_point;
    let mut start = 0;
    while start < shares.len() {
        let share = shares[start];
        let mut end = start + 1;
        while end < shares.len() && shares[end].to_bits() == share.to_bits() {
            end += 1;
        }
        if share > 0.0 {
            #[allow(clippy::cast_precision_loss)] // column counts are far below 2^24
            let (left, right) = (start as f32, end as f32);
            let run = egui::Rect::from_min_max(
                egui::pos2(rect.left() + left * column_width, rect.top()),
                egui::pos2(
                    (rect.left() + right * column_width).min(rect.right()),
                    rect.bottom(),
                ),
            );
            let color = palette.surface_active.lerp_to_gamma(palette.accent, share);
            painter.rect_filled(run, 0.0, color);
        }
        start = end;
    }
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // a width in pixels
fn pixel_columns(width: f32, per_point: f32) -> usize {
    (width * per_point).floor().max(0.0) as usize
}

#[allow(clippy::cast_precision_loss)] // piece counts shown as a percentage
fn have_percent(have: usize, total: usize) -> f64 {
    have as f64 / total as f64 * 100.0
}

/// The share of pieces on disk under each of `pixels` columns, `0.0..=1.0`.
/// With fewer pieces than columns a piece spans several columns.
#[must_use]
#[allow(clippy::cast_precision_loss)] // piece counts per column are small
pub fn downsample(pieces: &[bool], pixels: usize) -> Vec<f32> {
    let total = pieces.len();
    if total == 0 {
        return Vec::new();
    }
    (0..pixels)
        .map(|column| {
            let start = column * total / pixels;
            let end = ((column + 1) * total / pixels).clamp(start + 1, total);
            let have = pieces[start..end].iter().filter(|piece| **piece).count();
            have as f32 / (end - start) as f32
        })
        .collect()
}

fn files(ui: &mut Ui, torrent: &Torrent, data: Option<&DetailData>, actions: &mut Vec<Action>) {
    let Some(data) = data else {
        loading(ui);
        return;
    };
    if data.files.is_empty() {
        empty_state(
            ui,
            Icon::File,
            "No files yet",
            Some("The files show once the torrent's metadata is known."),
            None,
        );
        return;
    }
    let wanted = data.files.iter().filter(|file| file.wanted).count();
    ScrollArea::vertical()
        .auto_shrink([false, false])
        .show_rows(ui, ROW_HEIGHT, data.files.len(), |ui, range| {
            ui.spacing_mut().item_spacing.y = 0.0;
            for file in &data.files[range] {
                file_row(ui, torrent, data, file, wanted, actions);
            }
        });
}

fn file_row(
    ui: &mut Ui,
    torrent: &Torrent,
    data: &DetailData,
    file: &FileEntry,
    wanted: usize,
    actions: &mut Vec<Action>,
) {
    let palette = theme::palette(ui.ctx());
    let name = file.path.display().to_string();
    let last = file.wanted && wanted == 1;
    list_row(ui, ROW_HEIGHT, |ui| {
        let mut checked = file.wanted;
        ui.visuals_mut().widgets.inactive.bg_stroke = egui::Stroke::new(1.0, palette.dim);
        let response = ui.add_enabled(!last, egui::Checkbox::without_text(&mut checked));
        response.widget_info(|| {
            egui::WidgetInfo::selected(
                egui::WidgetType::Checkbox,
                !last,
                checked,
                format!("Download {name}"),
            )
        });
        if response.changed() {
            let files = data
                .files
                .iter()
                .filter(|other| {
                    if other.index == file.index {
                        checked
                    } else {
                        other.wanted
                    }
                })
                .map(|other| other.index)
                .collect();
            actions.push(Action::Op(Op::SetOnlyFiles {
                hash: torrent.hash.clone(),
                files,
            }));
        }
        response.on_disabled_hover_text("At least one file must be downloaded");
        let color = if file.wanted {
            palette.text
        } else {
            palette.dim
        };
        let name_width =
            (ui.available_width() - PERCENT_WIDTH - SIZE_WIDTH - space::M * 2.0).max(size::ICON);
        cell(ui, name_width, Align::Min, |ui| {
            ui.add(Label::new(RichText::new(&name).font(theme::body()).color(color)).truncate())
                .on_hover_text(&name);
        });
        cell(ui, PERCENT_WIDTH, Align::Max, |ui| {
            ui.label(
                RichText::new(file_percent(file))
                    .font(theme::callout())
                    .color(palette.secondary),
            );
        });
        cell(ui, SIZE_WIDTH, Align::Max, |ui| {
            ui.label(
                RichText::new(format::bytes(file.size))
                    .font(theme::callout())
                    .color(palette.secondary),
            );
        });
    });
}

fn file_percent(file: &FileEntry) -> String {
    if file.size == 0 {
        return "100%".to_owned();
    }
    let percent = u128::from(file.done.min(file.size)) * 100 / u128::from(file.size);
    format!("{percent}%")
}

fn cell(ui: &mut Ui, width: f32, align: Align, content: impl FnOnce(&mut Ui)) {
    let layout = if align == Align::Max {
        Layout::right_to_left(Align::Center)
    } else {
        Layout::left_to_right(Align::Center)
    };
    ui.allocate_ui_with_layout(Vec2::new(width, ROW_HEIGHT), layout, |ui| {
        ui.set_width(width);
        content(ui);
    });
}

fn trackers(ui: &mut Ui, data: Option<&DetailData>) {
    let Some(data) = data else {
        loading(ui);
        return;
    };
    if data.trackers.is_empty() {
        empty_state(ui, Icon::RadioTower, "No trackers", None, None);
        return;
    }
    let palette = theme::palette(ui.ctx());
    ScrollArea::vertical()
        .auto_shrink([false, false])
        .show_rows(ui, ROW_HEIGHT, data.trackers.len(), |ui, range| {
            ui.spacing_mut().item_spacing.y = 0.0;
            for url in &data.trackers[range] {
                let row = list_row(ui, ROW_HEIGHT, |ui| {
                    ui.add(Icon::RadioTower.image(palette.secondary, size::ICON));
                    ui.add(
                        Label::new(RichText::new(url).font(theme::body()).color(palette.text))
                            .truncate(),
                    );
                });
                row.widget_info(|| {
                    egui::WidgetInfo::labeled(egui::WidgetType::Button, true, format!("Copy {url}"))
                });
                if row.clicked() {
                    ui.ctx().copy_text(url.clone());
                }
                row.on_hover_text("Click to copy");
            }
        });
}

fn peers(ui: &mut Ui, data: Option<&DetailData>) {
    let Some(data) = data else {
        loading(ui);
        return;
    };
    if data.peers.is_empty() {
        empty_state(ui, Icon::Globe, "No peers connected", None, None);
        return;
    }
    let palette = theme::palette(ui.ctx());
    let widths = peer_widths(ui.available_width());
    peer_cells(
        ui,
        widths,
        &palette,
        true,
        &["Address", "Client", "Downloaded", "Uploaded"].map(str::to_owned),
    );
    ScrollArea::vertical()
        .auto_shrink([false, false])
        .show_rows(ui, ROW_HEIGHT, data.peers.len(), |ui, range| {
            ui.spacing_mut().item_spacing.y = 0.0;
            for peer in &data.peers[range] {
                list_row(ui, ROW_HEIGHT, |ui| {
                    peer_cells(ui, widths, &palette, false, &peer_texts(peer));
                });
            }
        });
}

fn peer_widths(available: f32) -> [f32; 4] {
    let number = 100.0;
    let rest = (available - number * 2.0 - space::M * 4.0).max(120.0);
    [rest * 0.5, rest * 0.5, number, number]
}

fn peer_texts(peer: &Peer) -> [String; 4] {
    [
        peer.address.clone(),
        peer.client.clone().unwrap_or_default(),
        format::bytes(peer.downloaded),
        format::bytes(peer.uploaded),
    ]
}

fn peer_cells(ui: &mut Ui, widths: [f32; 4], palette: &Palette, header: bool, texts: &[String; 4]) {
    let (font, color) = if header {
        (theme::callout(), palette.secondary)
    } else {
        (theme::body(), palette.text)
    };
    let draw = |ui: &mut Ui| {
        for (index, (width, text)) in widths.iter().zip(texts).enumerate() {
            let align = if index < 2 { Align::Min } else { Align::Max };
            cell(ui, *width, align, |ui| {
                ui.add(Label::new(RichText::new(text).font(font.clone()).color(color)).truncate());
            });
        }
    };
    if header {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = space::M;
            ui.add_space(space::XS);
            draw(ui);
        });
    } else {
        draw(ui);
    }
}

#[allow(clippy::cast_possible_truncation)] // a fraction within 0..=1
fn fraction(progress: f64) -> f32 {
    progress.clamp(0.0, 1.0) as f32
}

fn none_if_empty(text: &str) -> &str {
    if text.is_empty() { "None" } else { text }
}

fn date(at: Timestamp) -> String {
    if at == Timestamp::UNIX_EPOCH {
        return "Unknown".to_owned();
    }
    at.to_zoned(TimeZone::system())
        .strftime("%Y-%m-%d %H:%M")
        .to_string()
}
