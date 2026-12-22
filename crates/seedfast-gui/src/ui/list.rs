//! The torrents as a table and the row menu.

use std::cmp::Ordering;
use std::collections::BTreeSet;

use egui::{
    Align, Frame, Id, Key, Label, Layout, Margin, Modifiers, PopupCloseBehavior, Response,
    RichText, Sense, Stroke, Ui, Vec2,
};
use egui_extras::{Column as TableColumn, TableBuilder};
use jiff::Timestamp;
use jiff::tz::TimeZone;
use seedfast_core::import::Source;
use seedfast_core::model::{CategoryNode, Filter, Status, Torrent};

use super::format;
use super::menu::{self, Tone};
use super::tag_editor;
use super::widgets::{EmptyState, EmptyStateChoice, empty_state, empty_state_with, progress_bar};
use super::{Action, DraggedTorrents, FolderPurpose, ImportView, QBITTORRENT_OPEN, ViewModel};
use crate::backend::Op;
use crate::gui_state::{Column, Sort};
use crate::icons::Icon;
use crate::snapshot::Snapshot;
use crate::theme::{self, Palette, radius, size, space};

const HEADER_HEIGHT: f32 = 28.0;
const ROW_HEIGHT: f32 = size::SIDEBAR_ROW_HEIGHT;
const PERCENT_WIDTH: f32 = 36.0;
const BAR_WIDTH: f32 = 72.0;
const BAR_MIN_WIDTH: f32 = 32.0;
const NAME_SHARE: f32 = 0.4;
const MENU_WIDTH: f32 = 220.0;
const ARROW: f32 = 12.0;

pub const EMPTY_TITLE: &str = "No torrents";
pub const NO_MATCH_TITLE: &str = "No matching torrents";
pub const ADD: &str = "Add Torrent…";
pub const IMPORT_TITLE: &str = "Bring your torrents from qBittorrent";
pub const IMPORT: &str = "Import from qBittorrent";

/// The qBittorrent to offer: only while the whole list, unsearched, is what
/// shows.
fn import_offer(vm: &ViewModel) -> Option<&Source> {
    if vm.filter != Filter::All || !vm.search.trim().is_empty() {
        return None;
    }
    vm.import_source.as_deref()
}

fn offer_import(ui: &mut Ui, vm: &ViewModel, source: &Source, actions: &mut Vec<Action>) {
    let running = matches!(vm.import, Some(ImportView::Running));
    let found = format!("Found {}.", format::import_summary(source));
    let state = EmptyState {
        icon: Icon::Download,
        title: IMPORT_TITLE,
        text: Some(&found),
        warning: source.running.then_some(QBITTORRENT_OPEN),
        primary: (!running).then_some(IMPORT),
        secondary: (!running).then_some(ADD),
        busy: running.then_some("Importing…"),
    };
    match empty_state_with(ui, &state) {
        Some(EmptyStateChoice::Primary) => {
            actions.push(Action::Import(source.bt_backup.clone()));
        }
        Some(EmptyStateChoice::Secondary) => actions.push(Action::OpenAdd),
        None => {}
    }
}

#[must_use]
pub fn show(ui: &mut Ui, vm: &ViewModel) -> Vec<Action> {
    let palette = theme::palette(ui.ctx());
    let mut actions = Vec::new();
    let Some(snapshot) = vm.snapshot.as_deref() else {
        return actions;
    };
    let rows = vm.visible();
    if snapshot.torrents.is_empty() {
        if let Some(source) = import_offer(vm) {
            offer_import(ui, vm, source, &mut actions);
        } else if empty_state(
            ui,
            Icon::Inbox,
            EMPTY_TITLE,
            Some("Add a magnet link or a .torrent file to start."),
            Some(ADD),
        ) {
            actions.push(Action::OpenAdd);
        }
    } else if rows.is_empty() {
        empty_state(
            ui,
            Icon::Filter,
            NO_MATCH_TITLE,
            Some("Nothing fits the current filter or search."),
            None,
        );
    } else {
        table(ui, vm, snapshot, &rows, &palette, &mut actions);
    }
    actions
}

/// The order of `rows` by `sort`. Equal rows keep their order, in both
/// directions.
pub fn sort(rows: &mut [&Torrent], sort: Sort) {
    rows.sort_by(|a, b| {
        let ordering = compare(a, b, sort.column);
        if sort.descending {
            ordering.reverse()
        } else {
            ordering
        }
    });
}

fn compare(a: &Torrent, b: &Torrent, column: Column) -> Ordering {
    match column {
        Column::Name => lowercase(&a.name).cmp(lowercase(&b.name)),
        Column::Size => a.size.cmp(&b.size),
        Column::Progress => a.progress.total_cmp(&b.progress),
        Column::Status => a.state.label().cmp(b.state.label()),
        Column::Seeds => a.num_seeds.cmp(&b.num_seeds),
        Column::Peers => a.num_leechs.cmp(&b.num_leechs),
        Column::DownSpeed => a.dlspeed.cmp(&b.dlspeed),
        Column::UpSpeed => a.upspeed.cmp(&b.upspeed),
        Column::Eta => a.eta.unwrap_or(u64::MAX).cmp(&b.eta.unwrap_or(u64::MAX)),
        Column::Ratio => a.ratio.total_cmp(&b.ratio),
        Column::Category => lowercase(&a.category).cmp(lowercase(&b.category)),
        Column::Tags => a.tags.cmp(&b.tags),
        Column::Added => a.added_on.cmp(&b.added_on),
        Column::Completed => a.completion_on.cmp(&b.completion_on),
        Column::SavePath => a.save_path.cmp(&b.save_path),
        Column::Downloaded => a.downloaded.cmp(&b.downloaded),
        Column::Uploaded => a.uploaded.cmp(&b.uploaded),
        Column::SeedingTime => a.seeding_time.cmp(&b.seeding_time),
        Column::Trackers => a.trackers.cmp(&b.trackers),
    }
}

fn lowercase(text: &str) -> impl Iterator<Item = char> + '_ {
    text.chars().flat_map(char::to_lowercase)
}

fn title(column: Column) -> &'static str {
    match column {
        Column::Name => "Name",
        Column::Size => "Size",
        Column::Progress => "Progress",
        Column::Status => "Status",
        Column::Seeds => "Seeds",
        Column::Peers => "Peers",
        Column::DownSpeed => "Down",
        Column::UpSpeed => "Up",
        Column::Eta => "Time Left",
        Column::Ratio => "Ratio",
        Column::Category => "Category",
        Column::Tags => "Tags",
        Column::Added => "Added",
        Column::Completed => "Completed",
        Column::SavePath => "Save path",
        Column::Downloaded => "Downloaded",
        Column::Uploaded => "Uploaded",
        Column::SeedingTime => "Seeding time",
        Column::Trackers => "Trackers",
    }
}

fn hint(column: Column) -> Option<&'static str> {
    match column {
        Column::Seeds => Some("Connected seeds"),
        Column::Peers => Some("Connected peers"),
        Column::DownSpeed => Some("Download speed"),
        Column::UpSpeed => Some("Upload speed"),
        _ => None,
    }
}

fn right_aligned(column: Column) -> bool {
    matches!(
        column,
        Column::Size
            | Column::Seeds
            | Column::Peers
            | Column::DownSpeed
            | Column::UpSpeed
            | Column::Eta
            | Column::Ratio
            | Column::Downloaded
            | Column::Uploaded
            | Column::SeedingTime
    )
}

/// How much of the shared width a column takes, relative to the others.
/// Progress holds a bar and a percent; Status holds a word, or a bar while
/// downloading, with the percent beside it.
fn weight(column: Column) -> f32 {
    match column {
        Column::Progress => 1.5,
        _ => 1.0,
    }
}

/// The width of the Name column and the width of one unit of weight. Name
/// takes its share of `total`; the others split by weight what the gaps
/// between columns leave.
#[allow(clippy::cast_precision_loss)] // a handful of columns
fn widths(total: f32, columns: &[Column], gap: f32) -> (f32, f32) {
    let others: f32 = columns
        .iter()
        .filter(|c| **c != Column::Name)
        .map(|c| weight(*c))
        .sum();
    if others == 0.0 {
        return (total, 0.0);
    }
    let name = total * NAME_SHARE;
    let shared = total - name - gap * columns.len().saturating_sub(1) as f32;
    (name, (shared / others).max(0.0))
}

fn table(
    ui: &mut Ui,
    vm: &ViewModel,
    snapshot: &Snapshot,
    rows: &[&Torrent],
    palette: &Palette,
    actions: &mut Vec<Action>,
) {
    let columns: &[Column] = if vm.columns.is_empty() {
        &[Column::Name]
    } else {
        &vm.columns
    };
    let order: Vec<&str> = rows.iter().map(|t| t.hash.as_str()).collect();
    ui.scope(|ui| {
        ui.style_mut().interaction.selectable_labels = false;
        ui.spacing_mut().item_spacing.x = space::S;
        let total = ui.available_width() - ui.spacing().scroll.allocated_width();
        let (name, unit) = widths(total, columns, space::S);
        let mut builder = TableBuilder::new(ui)
            .id_salt(("seedfast-list", columns))
            .sense(Sense::click_and_drag())
            .resizable(false)
            .auto_shrink([false, false])
            .cell_layout(Layout::left_to_right(Align::Center));
        for column in columns {
            let width = if *column == Column::Name {
                name
            } else {
                unit * weight(*column)
            };
            builder = builder.column(TableColumn::exact(width).clip(true));
        }
        builder
            .header(HEADER_HEIGHT, |mut header| {
                for (at, column) in columns.iter().enumerate() {
                    let (_, response) = header.col(|ui| {
                        inset(ui, at, columns.len());
                        header_cell(ui, vm, *column, palette);
                    });
                    if let Some(hint) = hint(*column) {
                        response.clone().on_hover_text(hint);
                    }
                    header_menu(&response, columns, *column, palette, actions);
                }
            })
            .body(|body| {
                body.rows(ROW_HEIGHT, rows.len(), |mut row| {
                    let torrent = rows[row.index()];
                    row.set_selected(vm.selection.contains(&torrent.hash));
                    for (at, column) in columns.iter().enumerate() {
                        row.col(|ui| {
                            inset(ui, at, columns.len());
                            cell(ui, torrent, *column, palette);
                        });
                    }
                    let response = row.response();
                    row_input(&response, vm, &order, &torrent.hash, actions);
                    row_drag(&response, vm, &order, &torrent.hash, palette, actions);
                    row_menu(&response, vm, snapshot, &torrent.hash, palette, actions);
                });
            });
    });
    keys(ui, vm, &order, actions);
}

/// Keeps the first and the last column off the edges of the list.
fn inset(ui: &mut Ui, column: usize, columns: usize) {
    if column + 1 == columns {
        ui.set_max_width(ui.available_width() - space::M);
    }
    if column == 0 {
        ui.add_space(space::M);
    }
}

/// The keys the list answers while nothing is open over it: Enter shows
/// the torrent, Space starts or stops, Delete asks to delete, the arrows
/// move the selection.
fn keys(ui: &Ui, vm: &ViewModel, order: &[&str], actions: &mut Vec<Action>) {
    if vm.covered() || ui.memory(|memory| memory.focused().is_some()) {
        return;
    }
    let pressed = |key: Key| ui.input(|input| input.key_pressed(key));
    let step = i32::from(pressed(Key::ArrowDown)) - i32::from(pressed(Key::ArrowUp));
    if step != 0 && !order.is_empty() {
        let anchor = ui.data(|data| data.get_temp::<String>(anchor_id()));
        let at = anchor
            .as_deref()
            .filter(|hash| vm.selection.contains(*hash))
            .or_else(|| vm.selection.iter().next().map(String::as_str))
            .and_then(|hash| order.iter().position(|h| *h == hash));
        let next = match at {
            Some(at) if step > 0 => (at + 1).min(order.len() - 1),
            Some(at) => at.saturating_sub(1),
            None => 0,
        };
        let hash = order[next].to_owned();
        ui.data_mut(|data| data.insert_temp(anchor_id(), hash.clone()));
        actions.push(Action::SetSelection(BTreeSet::from([hash])));
        return;
    }
    let chosen: Vec<String> = order
        .iter()
        .filter(|hash| vm.selection.contains(**hash))
        .map(|hash| (*hash).to_owned())
        .collect();
    let Some(first) = chosen.first().and_then(|hash| vm.torrent(hash)) else {
        return;
    };
    if pressed(Key::Enter) && chosen.len() == 1 {
        actions.push(Action::ShowDetail(first.hash.clone()));
    } else if pressed(Key::Space) {
        let op = if first.state.is_stopped() {
            Op::Start(chosen)
        } else {
            Op::Stop(chosen)
        };
        actions.push(Action::Op(op));
    } else if pressed(Key::Delete) {
        actions.push(Action::AskDelete(chosen));
    }
}

fn header_cell(ui: &mut Ui, vm: &ViewModel, column: Column, palette: &Palette) {
    let right = right_aligned(column);
    let layout = if right {
        Layout::right_to_left(Align::Center)
    } else {
        Layout::left_to_right(Align::Center)
    };
    ui.with_layout(layout, |ui| {
        ui.spacing_mut().item_spacing.x = space::XS;
        let sorted = (!vm.sort.manual && vm.sort.column == column).then_some(vm.sort.descending);
        let ink = if sorted.is_some() {
            palette.text
        } else {
            palette.dim
        };
        let label = Label::new(
            RichText::new(title(column))
                .font(theme::subheadline())
                .color(ink),
        )
        .truncate();
        let arrow = |ui: &mut Ui| {
            if let Some(descending) = sorted {
                let icon = if descending {
                    Icon::ArrowDown
                } else {
                    Icon::ArrowUp
                };
                ui.add(icon.image(palette.secondary, ARROW));
            }
        };
        if right {
            arrow(ui);
            ui.add(label);
        } else {
            ui.add(label);
            arrow(ui);
        }
    });
}

fn header_menu(
    response: &Response,
    columns: &[Column],
    column: Column,
    palette: &Palette,
    actions: &mut Vec<Action>,
) {
    if response.clicked() {
        actions.push(Action::SortBy(column));
    }
    popup(response, palette, PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
        let at = columns.iter().position(|c| *c == column).unwrap_or(0);
        let before = actions.len();
        let tone = |enabled: bool| {
            if enabled {
                Tone::Normal
            } else {
                Tone::Disabled
            }
        };
        if menu::item(ui, palette, Icon::ChevronLeft, "Move Left", tone(at > 0)) {
            let mut moved = columns.to_vec();
            moved.swap(at, at - 1);
            actions.push(Action::SetColumns(moved));
        }
        let last = at + 1 >= columns.len();
        if menu::item(ui, palette, Icon::ChevronRight, "Move Right", tone(!last)) {
            let mut moved = columns.to_vec();
            moved.swap(at, at + 1);
            actions.push(Action::SetColumns(moved));
        }
        if column != Column::Name
            && menu::item(
                ui,
                palette,
                Icon::EyeOff,
                &format!("Hide {}", title(column)),
                Tone::Normal,
            )
        {
            actions.push(Action::SetColumns(
                columns.iter().copied().filter(|c| *c != column).collect(),
            ));
        }
        let hidden: Vec<Column> = Column::ALL
            .into_iter()
            .filter(|c| !columns.contains(c))
            .collect();
        if !hidden.is_empty() {
            ui.separator();
        }
        for shown in hidden {
            if menu::item(
                ui,
                palette,
                Icon::Plus,
                &format!("Show {}", title(shown)),
                Tone::Normal,
            ) {
                let mut with = columns.to_vec();
                with.push(shown);
                actions.push(Action::SetColumns(with));
            }
        }
        if actions.len() > before {
            ui.close();
        }
    });
}

fn popup<'a>(response: &Response, palette: &Palette, close: PopupCloseBehavior) -> egui::Popup<'a> {
    let frame = Frame::new()
        .fill(palette.overlay)
        .stroke(egui::Stroke::new(1.0, palette.outline))
        .corner_radius(radius::CARD)
        .inner_margin(Margin::same(6));
    egui::Popup::context_menu(response)
        .width(MENU_WIDTH)
        .frame(frame)
        .close_behavior(close)
}

fn cell(ui: &mut Ui, t: &Torrent, column: Column, palette: &Palette) {
    if right_aligned(column) {
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            cell_content(ui, t, column, palette);
        });
    } else {
        cell_content(ui, t, column, palette);
    }
}

fn cell_content(ui: &mut Ui, t: &Torrent, column: Column, palette: &Palette) {
    let secondary = palette.secondary;
    match column {
        Column::Name => {
            let ink = if t.state.is_stopped() {
                palette.secondary
            } else {
                palette.text
            };
            text(ui, &t.name, ink).on_hover_text(&t.name);
        }
        Column::Progress => progress_cell(ui, t, palette),
        Column::Status => status_cell(ui, t, palette),
        Column::Size => {
            let shown = if t.has_metadata {
                format::bytes(t.size)
            } else {
                "-".to_owned()
            };
            text(ui, &shown, secondary);
        }
        Column::Seeds => {
            text(ui, &t.num_seeds.to_string(), secondary);
        }
        Column::Peers => {
            text(ui, &t.num_leechs.to_string(), secondary);
        }
        Column::DownSpeed => {
            text(ui, &rate(t.dlspeed), secondary);
        }
        Column::UpSpeed => {
            text(ui, &rate(t.upspeed), secondary);
        }
        Column::Eta => {
            text(ui, &t.eta.map_or_else(String::new, format::eta), secondary);
        }
        Column::Ratio => {
            text(ui, &format!("{:.2}", t.ratio), secondary);
        }
        Column::Category => {
            text(ui, &t.category, secondary);
        }
        Column::Tags => {
            text(ui, &t.tags.join(", "), secondary);
        }
        Column::Added => {
            text(ui, &date(t.added_on), secondary);
        }
        Column::Completed => {
            let shown = t.completion_on.map_or_else(String::new, date);
            text(ui, &shown, secondary);
        }
        Column::SavePath => {
            text(ui, &t.save_path.display().to_string(), secondary);
        }
        Column::Downloaded => {
            text(ui, &format::bytes(t.downloaded), secondary);
        }
        Column::Uploaded => {
            text(ui, &format::bytes(t.uploaded), secondary);
        }
        Column::SeedingTime => {
            text(ui, &format::duration(t.seeding_time), secondary);
        }
        Column::Trackers => {
            text(ui, &t.trackers.join(", "), secondary);
        }
    }
}

fn text(ui: &mut Ui, text: &str, color: egui::Color32) -> Response {
    ui.add(Label::new(RichText::new(text).font(theme::body()).color(color)).truncate())
}

fn rate(bytes_per_second: u64) -> String {
    if bytes_per_second == 0 {
        String::new()
    } else {
        format::speed(bytes_per_second)
    }
}

fn date(at: Timestamp) -> String {
    at.to_zoned(TimeZone::system())
        .strftime("%Y-%m-%d %H:%M")
        .to_string()
}

#[allow(clippy::cast_possible_truncation)] // a fraction of one
fn progress_cell(ui: &mut Ui, t: &Torrent, palette: &Palette) {
    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
        ui.spacing_mut().item_spacing.x = space::S;
        let percent = (t.progress.clamp(0.0, 1.0) * 100.0).floor();
        ui.allocate_ui_with_layout(
            Vec2::new(PERCENT_WIDTH, ui.available_height()),
            Layout::right_to_left(Align::Center),
            |ui| text(ui, &format!("{percent:.0}%"), palette.secondary),
        );
        progress_bar(ui, "Progress", Some(t.progress.clamp(0.0, 1.0) as f32));
    });
}

fn width_of(ui: &Ui, text: &str) -> f32 {
    ui.painter()
        .layout_no_wrap(text.to_owned(), theme::body(), egui::Color32::PLACEHOLDER)
        .size()
        .x
}

/// The word, with the precise phrase on hover. A download that is moving
/// shows the bar in place of the word; any unfinished one adds the percent,
/// which is left out whole when the cell has no room for it.
#[allow(clippy::cast_possible_truncation)] // a fraction of one
fn status_cell(ui: &mut Ui, t: &Torrent, palette: &Palette) {
    let word = t.state.label();
    let errored = t.state.is_errored();
    let unfinished = t.progress < 1.0 && !errored;
    let fraction = t.progress.clamp(0.0, 1.0);
    ui.spacing_mut().item_spacing.x = space::S;
    let room = ui.available_width();
    let percent = unfinished.then(|| format!("{:.0}%", (fraction * 100.0).floor()));
    let percent_room = percent
        .as_deref()
        .map_or(0.0, |percent| space::S + width_of(ui, percent));
    let (shown, fits) = if unfinished && t.state.status() == Status::Downloading {
        let fits = room - percent_room >= BAR_MIN_WIDTH;
        let bar = if fits { room - percent_room } else { room };
        let shown = ui
            .allocate_ui_with_layout(
                Vec2::new(bar.min(BAR_WIDTH), ui.available_height()),
                Layout::left_to_right(Align::Center),
                |ui| progress_bar(ui, word, Some(fraction as f32)),
            )
            .inner;
        (shown, fits)
    } else {
        let fits = unfinished && width_of(ui, word) + percent_room <= room;
        let color = if errored {
            palette.danger
        } else {
            palette.secondary
        };
        (text(ui, word, color), fits)
    };
    let detail = t.state.detail();
    if detail != word {
        shown.on_hover_text(detail);
    }
    if fits && let Some(percent) = percent {
        text(ui, &percent, palette.secondary);
    }
}

/// Carries the row, or the whole selection when the row is part of it, and
/// marks where it would land among the other rows.
fn row_drag(
    response: &Response,
    vm: &ViewModel,
    order: &[&str],
    hash: &str,
    palette: &Palette,
    actions: &mut Vec<Action>,
) {
    if response.drag_started() {
        let hashes = if vm.selection.contains(hash) {
            order
                .iter()
                .filter(|h| vm.selection.contains(**h))
                .map(|h| (*h).to_owned())
                .collect()
        } else {
            vec![hash.to_owned()]
        };
        response.dnd_set_drag_payload(DraggedTorrents(hashes));
    }
    let Some(dragged) = response.dnd_hover_payload::<DraggedTorrents>() else {
        return;
    };
    if dragged.0.iter().any(|h| h == hash) {
        return;
    }
    let rect = response.rect;
    let after = response
        .ctx
        .pointer_interact_pos()
        .is_some_and(|pos| pos.y > rect.center().y);
    let y = if after { rect.bottom() } else { rect.top() };
    response.ctx.layer_painter(response.layer_id).hline(
        rect.x_range(),
        y,
        Stroke::new(2.0, palette.accent),
    );
    if response.dnd_release_payload::<DraggedTorrents>().is_some() {
        actions.push(Action::Reorder {
            hashes: dragged.0.clone(),
            target: hash.to_owned(),
            after,
        });
    }
}

fn anchor_id() -> Id {
    Id::new("seedfast-list-anchor")
}

fn row_input(
    response: &Response,
    vm: &ViewModel,
    order: &[&str],
    hash: &str,
    actions: &mut Vec<Action>,
) {
    if response.secondary_clicked() && !vm.selection.contains(hash) {
        actions.push(Action::SetSelection(BTreeSet::from([hash.to_owned()])));
        return;
    }
    if !response.clicked() {
        return;
    }
    let ctx = &response.ctx;
    let modifiers = ctx.input(|input| input.modifiers);
    let anchor = ctx.data(|data| data.get_temp::<String>(anchor_id()));
    if !modifiers.shift {
        ctx.data_mut(|data| data.insert_temp(anchor_id(), hash.to_owned()));
    }
    if modifiers.command || modifiers.shift {
        let next = next_selection(&vm.selection, order, anchor.as_deref(), hash, modifiers);
        actions.push(Action::SetSelection(next));
    } else {
        actions.push(Action::ShowDetail(hash.to_owned()));
    }
}

/// The selection after a click on `clicked` with a modifier: Ctrl toggles
/// it, Shift takes the rows from `anchor` to it.
fn next_selection(
    selection: &BTreeSet<String>,
    order: &[&str],
    anchor: Option<&str>,
    clicked: &str,
    modifiers: Modifiers,
) -> BTreeSet<String> {
    if modifiers.command {
        let mut next = selection.clone();
        if !next.remove(clicked) {
            next.insert(clicked.to_owned());
        }
        return next;
    }
    if modifiers.shift
        && let Some(from) = anchor.and_then(|a| order.iter().position(|h| *h == a))
        && let Some(to) = order.iter().position(|h| *h == clicked)
    {
        let (low, high) = (from.min(to), from.max(to));
        return order[low..=high].iter().map(|h| (*h).to_owned()).collect();
    }
    BTreeSet::from([clicked.to_owned()])
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Root,
    Category,
    Tags,
}

fn row_menu(
    response: &Response,
    vm: &ViewModel,
    snapshot: &Snapshot,
    hash: &str,
    palette: &Palette,
    actions: &mut Vec<Action>,
) {
    let page_id = Id::new("seedfast-row-menu-page");
    if response.secondary_clicked() {
        response
            .ctx
            .data_mut(|data| data.insert_temp(page_id, Page::Root));
    }
    popup(response, palette, PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
        let page = ui
            .data(|data| data.get_temp::<Page>(page_id))
            .unwrap_or(Page::Root);
        let hashes: Vec<String> = if vm.selection.contains(hash) {
            vm.selection.iter().cloned().collect()
        } else {
            vec![hash.to_owned()]
        };
        let torrents: Vec<&Torrent> = hashes.iter().filter_map(|h| vm.torrent(h)).collect();
        let mut menu = RowMenu {
            ui,
            palette,
            hashes,
            torrents,
            actions,
            page_id,
        };
        match page {
            Page::Root => menu.root(),
            Page::Category => menu.categories(snapshot),
            Page::Tags => menu.tags(snapshot),
        }
    });
}

struct RowMenu<'a, 'ui> {
    ui: &'ui mut Ui,
    palette: &'a Palette,
    hashes: Vec<String>,
    torrents: Vec<&'a Torrent>,
    actions: &'a mut Vec<Action>,
    page_id: Id,
}

impl RowMenu<'_, '_> {
    fn item(&mut self, icon: Icon, label: &str, tone: Tone) -> bool {
        menu::item(self.ui, self.palette, icon, label, tone)
    }

    /// Runs `action` and closes the menu.
    fn done(&mut self, action: Action) {
        self.actions.push(action);
        self.ui.close();
    }

    fn goto(&mut self, page: Page) {
        let id = self.page_id;
        self.ui.data_mut(|data| data.insert_temp(id, page));
    }

    fn root(&mut self) {
        let single = self.torrents.len() == 1;
        let for_one = if single { Tone::Normal } else { Tone::Disabled };
        if self.item(Icon::Play, "Start", Tone::Normal) {
            self.done(Action::Op(Op::Start(self.hashes.clone())));
        }
        if self.item(Icon::Square, "Stop", Tone::Normal) {
            self.done(Action::Op(Op::Stop(self.hashes.clone())));
        }
        if self.item(Icon::Refresh, "Recheck", Tone::Normal) {
            self.done(Action::Op(Op::Recheck(self.hashes.clone())));
        }
        self.ui.separator();
        if self.item(Icon::Folder, "Set Category…", Tone::Normal) {
            self.goto(Page::Category);
        }
        if self.item(Icon::Tag, "Tags…", Tone::Normal) {
            self.goto(Page::Tags);
        }
        if self.item(Icon::FolderOpen, "Move Data…", Tone::Normal) {
            self.done(Action::PickFolder(FolderPurpose::Move(self.hashes.clone())));
        }
        self.ui.separator();
        if self.item(Icon::Magnet, "Copy Magnet Link", Tone::Normal) {
            let magnets: Vec<&str> = self
                .torrents
                .iter()
                .map(|t| t.magnet_uri.as_str())
                .collect();
            self.ui.ctx().copy_text(magnets.join("\n"));
            self.ui.close();
        }
        if self.item(Icon::ExternalLink, "Open Folder", for_one)
            && let Some(t) = self.torrents.first()
        {
            let folder = if t.content_path.is_dir() {
                t.content_path.clone()
            } else {
                t.save_path.clone()
            };
            self.done(Action::OpenFolder(folder));
        }
        if self.item(Icon::File, "Show Details", for_one)
            && let Some(t) = self.torrents.first()
        {
            self.done(Action::ShowDetail(t.hash.clone()));
        }
        self.ui.separator();
        if self.item(Icon::Trash, "Delete…", Tone::Danger) {
            self.done(Action::AskDelete(self.hashes.clone()));
        }
    }

    fn back(&mut self) {
        if self.item(Icon::ChevronLeft, "Back", Tone::Normal) {
            self.goto(Page::Root);
        }
        self.ui.separator();
    }

    fn categories(&mut self, snapshot: &Snapshot) {
        self.back();
        let mut paths = vec![""];
        flatten(&snapshot.categories, &mut paths);
        for path in paths {
            let (icon, label) = if path.is_empty() {
                (Icon::Inbox, "Uncategorized")
            } else {
                (Icon::Folder, path)
            };
            if self.item(icon, label, Tone::Normal) {
                self.done(Action::Op(Op::SetCategory {
                    hashes: self.hashes.clone(),
                    category: path.to_owned(),
                }));
            }
        }
    }

    fn tags(&mut self, snapshot: &Snapshot) {
        self.back();
        for tag in &snapshot.tags {
            let on_all = self.torrents.iter().all(|t| t.tags.contains(tag));
            let icon = if on_all { Icon::Check } else { Icon::Tag };
            if self.item(icon, tag, Tone::Normal) {
                let hashes = self.hashes.clone();
                let tags = BTreeSet::from([tag.clone()]);
                self.done(Action::Op(if on_all {
                    Op::RemoveTags { hashes, tags }
                } else {
                    Op::AddTags { hashes, tags }
                }));
            }
        }
        if !snapshot.tags.is_empty() {
            self.ui.separator();
        }
        let id = Id::new("seedfast-row-menu-new-tag");
        if let Some(tag) = tag_editor::new_tag(self.ui, id) {
            self.done(Action::Op(Op::AddTags {
                hashes: self.hashes.clone(),
                tags: BTreeSet::from([tag]),
            }));
        }
    }
}

fn flatten<'a>(nodes: &'a [CategoryNode], out: &mut Vec<&'a str>) {
    for node in nodes {
        out.push(&node.path);
        flatten(&node.children, out);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(got: (f32, f32), want: (f32, f32)) -> bool {
        (got.0 - want.0).abs() < 0.001 && (got.1 - want.1).abs() < 0.001
    }

    #[test]
    fn the_name_takes_forty_percent_and_the_rest_is_shared() {
        let columns = [Column::Name, Column::Size, Column::Seeds, Column::Peers];
        assert!(close(widths(1000.0, &columns, 0.0), (400.0, 200.0)));
    }

    #[test]
    fn the_name_alone_takes_everything() {
        assert!(close(widths(1000.0, &[Column::Name], 8.0), (1000.0, 0.0)));
    }

    #[test]
    fn the_gaps_come_out_of_the_shared_part() {
        let columns = [Column::Name, Column::Size, Column::Seeds];
        assert!(close(widths(1000.0, &columns, 10.0), (400.0, 290.0)));
    }

    #[test]
    fn progress_takes_more_than_status() {
        let columns = [Column::Name, Column::Progress, Column::Status];
        let (_, unit) = widths(1000.0, &columns, 0.0);
        assert!(close(
            (
                unit * weight(Column::Progress),
                unit * weight(Column::Status)
            ),
            (360.0, 240.0)
        ));
    }
}
