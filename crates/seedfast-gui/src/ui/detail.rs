//! One torrent in full: facts, files, trackers and peers.

use egui::{Align, Key, Label, Layout, Modifiers, RichText, ScrollArea, Sense, Ui, Vec2};
use jiff::Timestamp;
use jiff::tz::TimeZone;
use seedfast_core::engine::{FileEntry, Peer};
use seedfast_core::model::Torrent;

use super::format;
use super::widgets::{
    BadgeSize, ButtonKind, button_with_icon, empty_state, inline_error, list_row, progress_bar,
    segmented, status_badge, toolbar,
};
use super::{Action, DetailTab, DetailView, ViewModel};
use crate::backend::Op;
use crate::icons::Icon;
use crate::snapshot::DetailData;
use crate::theme::{self, Palette, size, space};

const TABS: [(DetailTab, &str); 4] = [
    (DetailTab::General, "General"),
    (DetailTab::Files, "Files"),
    (DetailTab::Trackers, "Trackers"),
    (DetailTab::Peers, "Peers"),
];
const SIDE: i8 = 20;
const FACT_LABEL_WIDTH: f32 = 140.0;
const OPEN_FOLDER_WIDTH: f32 = 160.0;
const ROW_HEIGHT: f32 = 36.0;
const PIECES_HEIGHT: f32 = 14.0;
const PERCENT_WIDTH: f32 = 56.0;
const SIZE_WIDTH: f32 = 84.0;

#[must_use]
pub fn show(ui: &mut Ui, vm: &ViewModel, detail: &DetailView) -> Vec<Action> {
    let mut actions = Vec::new();
    let modal_open = vm.add.is_some() || vm.deleting.is_some();
    if !modal_open && ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape)) {
        actions.push(Action::CloseDetail);
    }
    let Some(torrent) = vm.torrent(&detail.hash) else {
        padded(ui, |ui| {
            ui.add_space(space::M);
            back_button(ui, &mut actions);
        });
        empty_state(
            ui,
            Icon::Inbox,
            "This torrent is no longer in the list",
            None,
            None,
        );
        return actions;
    };
    padded(ui, |ui| {
        ui.add_space(space::M);
        back_button(ui, &mut actions);
    });
    header(ui, torrent, &mut actions);
    padded(ui, |ui| {
        let selected = TABS
            .iter()
            .position(|(tab, _)| *tab == detail.tab)
            .unwrap_or(0);
        let labels: Vec<&str> = TABS.iter().map(|(_, label)| *label).collect();
        if let Some(index) = segmented(ui, selected, &labels) {
            actions.push(Action::SelectDetailTab(TABS[index].0));
        }
        ui.add_space(space::S);
    });
    let data = detail
        .data
        .as_deref()
        .filter(|data| data.hash == detail.hash);
    padded(ui, |ui| match detail.tab {
        DetailTab::General => general(ui, torrent, data, &mut actions),
        DetailTab::Files => files(ui, torrent, data, &mut actions),
        DetailTab::Trackers => trackers(ui, data),
        DetailTab::Peers => peers(ui, data),
    });
    actions
}

fn padded<R>(ui: &mut Ui, content: impl FnOnce(&mut Ui) -> R) -> R {
    egui::Frame::new()
        .inner_margin(egui::Margin::symmetric(SIDE, 0))
        .show(ui, content)
        .inner
}

fn back_button(ui: &mut Ui, actions: &mut Vec<Action>) {
    if button_with_icon(ui, ButtonKind::Secondary, Some(Icon::ChevronLeft), "Back").clicked() {
        actions.push(Action::CloseDetail);
    }
}

fn header(ui: &mut Ui, torrent: &Torrent, actions: &mut Vec<Action>) {
    let hashes = vec![torrent.hash.clone()];
    toolbar(ui, &torrent.name, torrent.state.label(), |ui| {
        if button_with_icon(ui, ButtonKind::Destructive, Some(Icon::Trash), "Delete").clicked() {
            actions.push(Action::AskDelete(hashes.clone()));
        }
        let (icon, label, op) = if torrent.state.is_stopped() {
            (Icon::Play, "Start", Op::Start(hashes.clone()))
        } else {
            (Icon::Square, "Stop", Op::Stop(hashes.clone()))
        };
        if button_with_icon(ui, ButtonKind::Secondary, Some(icon), label).clicked() {
            actions.push(Action::Op(op));
        }
    });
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

fn fact(ui: &mut Ui, label: &str, value: impl FnOnce(&mut Ui)) {
    let palette = theme::palette(ui.ctx());
    ui.horizontal(|ui| {
        ui.set_min_height(size::CONTROL_HEIGHT);
        ui.allocate_ui_with_layout(
            Vec2::new(FACT_LABEL_WIDTH, size::CONTROL_HEIGHT),
            Layout::left_to_right(Align::Center),
            |ui| {
                ui.label(
                    RichText::new(label)
                        .font(theme::callout())
                        .color(palette.secondary),
                );
            },
        );
        value(ui);
    });
}

fn text_fact(ui: &mut Ui, label: &str, value: &str) {
    let palette = theme::palette(ui.ctx());
    fact(ui, label, |ui| {
        ui.add(Label::new(RichText::new(value).font(theme::body()).color(palette.text)).truncate())
            .on_hover_text(value);
    });
}

fn general(ui: &mut Ui, torrent: &Torrent, data: Option<&DetailData>, actions: &mut Vec<Action>) {
    let palette = theme::palette(ui.ctx());
    ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            if let Some(error) = &torrent.error {
                inline_error(ui, error);
                ui.add_space(space::S);
            }
            fact(ui, "Status", |ui| {
                status_badge(ui, torrent.state, BadgeSize::Regular);
            });
            text_fact(ui, "Progress", &percent(torrent.progress));
            progress_bar(ui, "Download progress", Some(fraction(torrent.progress)));
            ui.add_space(space::S);
            text_fact(ui, "Size", &format::bytes(torrent.size));
            text_fact(ui, "Downloaded", &format::bytes(torrent.downloaded));
            text_fact(ui, "Uploaded", &format::bytes(torrent.uploaded));
            text_fact(ui, "Ratio", &format!("{:.2}", torrent.ratio));
            text_fact(ui, "Seeding time", &format::duration(torrent.seeding_time));
            text_fact(ui, "Download speed", &format::speed(torrent.dlspeed));
            text_fact(ui, "Upload speed", &format::speed(torrent.upspeed));
            let eta = torrent.eta.map_or_else(
                || {
                    if torrent.state.is_complete() {
                        "Done".to_owned()
                    } else {
                        "Unknown".to_owned()
                    }
                },
                format::eta,
            );
            text_fact(ui, "Time left", &eta);
            text_fact(
                ui,
                "Connected",
                &format!(
                    "{} seeds, {} other peers",
                    torrent.num_seeds, torrent.num_leechs
                ),
            );
            text_fact(ui, "Added", &date(torrent.added_on));
            let completed = torrent
                .completion_on
                .map_or_else(|| "Not yet".to_owned(), date);
            text_fact(ui, "Completed", &completed);
            text_fact(ui, "Category", none_if_empty(&torrent.category));
            text_fact(ui, "Tags", none_if_empty(&torrent.tags.join(", ")));
            save_path(ui, torrent, &palette, actions);
            text_fact(
                ui,
                "Content path",
                &torrent.content_path.display().to_string(),
            );
            fact(ui, "Hash", |ui| {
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
            ui.add_space(space::M);
            match data {
                Some(data) => pieces(ui, &data.pieces),
                None => loading(ui),
            }
            ui.add_space(space::L);
        });
}

fn save_path(ui: &mut Ui, torrent: &Torrent, palette: &Palette, actions: &mut Vec<Action>) {
    fact(ui, "Save path", |ui| {
        let path = torrent.save_path.display().to_string();
        let width = (ui.available_width() - OPEN_FOLDER_WIDTH).max(80.0);
        ui.allocate_ui_with_layout(
            Vec2::new(width, size::CONTROL_HEIGHT),
            Layout::left_to_right(Align::Center),
            |ui| {
                ui.add(
                    Label::new(RichText::new(&path).font(theme::body()).color(palette.text))
                        .truncate(),
                )
                .on_hover_text(&path);
            },
        );
        if button_with_icon(
            ui,
            ButtonKind::Secondary,
            Some(Icon::FolderOpen),
            "Open Folder",
        )
        .clicked()
        {
            actions.push(Action::OpenFolder(torrent.save_path.clone()));
        }
    });
}

fn pieces(ui: &mut Ui, pieces: &[bool]) {
    let have = pieces.iter().filter(|piece| **piece).count();
    text_fact(ui, "Pieces", &format!("{have} of {}", pieces.len()));
    pieces_bar(ui, pieces);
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

fn percent(progress: f64) -> String {
    format!("{:.1}%", progress.clamp(0.0, 1.0) * 100.0)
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
