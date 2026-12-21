//! The filters on the left: status, the category tree and tags, with the
//! window menu on top and the speeds at the foot.

use std::collections::BTreeSet;

use egui::{Frame, Id, Margin, RichText, Sense, Stroke, Ui, Vec2};
use seedfast_core::model::{CategoryNode, Filter, StateFilter, Torrent};

use super::widgets::{SidebarRow, fold_clicked, sidebar_row};
use super::{Action, DraggedCategory, DraggedTorrents, ViewModel, format, menu};
use crate::backend::Op;
use crate::gui_state::{SIDEBAR_MAX_WIDTH, SIDEBAR_MIN_WIDTH};
use crate::icons::Icon;
use crate::snapshot::Snapshot;
use crate::theme::{self, Palette, radius, space};

/// Width changes smaller than this are layout rounding, not a drag.
const RESIZE_SLACK: f32 = 1.0;
const HEADER_HEIGHT: f32 = 48.0;
const HEADING_HEIGHT: f32 = 26.0;
const CHEVRON: f32 = 12.0;
const SPEED_ICON: f32 = 12.0;
/// How long a drag rests on a closed branch before it opens.
const SPRING_SECONDS: f64 = 0.6;

pub const TITLE: &str = "seedfast";
pub const ALL: &str = "All Torrents";
pub const UNCATEGORIZED: &str = "Uncategorized";
pub const STATUS: &str = "Status";
pub const CATEGORIES: &str = "Categories";
pub const TAGS: &str = "Tags";
pub const TRACKERS: &str = "Trackers";

const STATES: [StateFilter; 4] = [
    StateFilter::Downloading,
    StateFilter::Seeding,
    StateFilter::Stopped,
    StateFilter::Errored,
];

#[must_use]
pub fn show(ui: &mut Ui, vm: &ViewModel) -> Vec<Action> {
    let palette = theme::palette(ui.ctx());
    let mut actions = Vec::new();
    let panel = egui::Panel::left("seedfast-sidebar")
        .resizable(true)
        .default_size(vm.sidebar_width)
        .size_range(SIDEBAR_MIN_WIDTH..=SIDEBAR_MAX_WIDTH)
        .show_separator_line(true)
        .frame(Frame::new().fill(palette.panel));
    let response = panel.show(ui, |ui| {
        header(ui, vm, &palette, &mut actions);
        let online = vm.engine_failed.is_none();
        let Some(snapshot) = vm.snapshot.as_deref().filter(|_| online) else {
            return;
        };
        footer(ui, snapshot, &palette);
        egui::CentralPanel::default()
            .frame(Frame::new().inner_margin(Margin {
                left: 8,
                right: 8,
                top: 0,
                bottom: 12,
            }))
            .show(ui, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    let mut sidebar = Sidebar {
                        vm,
                        snapshot,
                        palette: &palette,
                        actions: &mut actions,
                        spring: None,
                    };
                    sidebar.all(ui);
                    sidebar.states(ui);
                    sidebar.categories(ui);
                    sidebar.tags(ui);
                    sidebar.trackers(ui);
                    let resting = sidebar.spring.take();
                    spring(ui, resting);
                });
            });
    });
    let width = response.response.rect.width();
    let dragging = ui.input(|input| input.pointer.any_down());
    if !dragging && (width - vm.sidebar_width).abs() > RESIZE_SLACK {
        actions.push(Action::ResizeSidebar(width));
    }
    actions
}

fn header(ui: &mut Ui, vm: &ViewModel, palette: &Palette, actions: &mut Vec<Action>) {
    egui::Panel::top("seedfast-sidebar-header")
        .exact_size(HEADER_HEIGHT)
        .show_separator_line(false)
        .frame(Frame::new().inner_margin(Margin {
            left: 16,
            right: 10,
            top: 0,
            bottom: 0,
        }))
        .show(ui, |ui| {
            ui.horizontal_centered(|ui| {
                ui.label(
                    RichText::new(TITLE)
                        .font(theme::headline())
                        .color(palette.text),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    actions.extend(menu::app_menu(ui, vm.menu()));
                });
            });
        });
}

fn footer(ui: &mut Ui, snapshot: &Snapshot, palette: &Palette) {
    egui::Panel::bottom("seedfast-sidebar-footer")
        .show_separator_line(true)
        .frame(Frame::new().inner_margin(Margin::symmetric(16, 10)))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = space::L;
                speed(
                    ui,
                    palette,
                    Icon::ArrowDown,
                    "Download speed",
                    snapshot.server.dl_info_speed,
                );
                speed(
                    ui,
                    palette,
                    Icon::ArrowUp,
                    "Upload speed",
                    snapshot.server.up_info_speed,
                );
            });
            if let Some(free) = snapshot.free_space {
                ui.add_space(space::XS);
                ui.label(
                    RichText::new(format::free(free))
                        .font(theme::subheadline())
                        .color(palette.dim),
                )
                .on_hover_text("Free space on the download folder's disk");
            }
        });
}

fn speed(ui: &mut Ui, palette: &Palette, icon: Icon, hint: &str, bytes_per_second: u64) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = space::XS;
        ui.add(icon.image(palette.dim, SPEED_ICON));
        ui.label(
            RichText::new(format::speed(bytes_per_second))
                .font(theme::subheadline())
                .color(palette.secondary),
        );
    })
    .response
    .on_hover_text(hint);
}

/// The branch a drag rests on, opened once it has rested long enough.
struct Resting {
    key: Id,
    open: Id,
}

fn spring(ui: &Ui, resting: Option<Resting>) {
    let id = Id::new("seedfast-sidebar-spring");
    let Some(resting) = resting else {
        ui.data_mut(|data| data.remove::<(Id, f64)>(id));
        return;
    };
    let now = ui.input(|input| input.time);
    let since = match ui.data(|data| data.get_temp::<(Id, f64)>(id)) {
        Some((key, since)) if key == resting.key => since,
        _ => {
            ui.data_mut(|data| data.insert_temp(id, (resting.key, now)));
            now
        }
    };
    if now - since >= SPRING_SECONDS {
        ui.data_mut(|data| data.insert_persisted(resting.open, true));
    } else {
        ui.ctx().request_repaint();
    }
}

fn open_id(section: &str, path: &str) -> Id {
    Id::new(("seedfast-sidebar-open", section, path))
}

fn is_open(ui: &Ui, id: Id, default: bool) -> bool {
    ui.data_mut(|data| data.get_persisted::<bool>(id))
        .unwrap_or(default)
}

fn set_open(ui: &Ui, id: Id, open: bool) {
    ui.data_mut(|data| data.insert_persisted(id, open));
}

fn parent(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(parent, _)| parent)
}

fn below(path: &str, ancestor: &str) -> bool {
    path.strip_prefix(ancestor)
        .is_some_and(|rest| rest.starts_with('/'))
}

fn category_icon(name: &str) -> Icon {
    match name {
        "Movies" => Icon::Film,
        "Shows" => Icon::Tv,
        "Books" => Icon::Book,
        "Games" => Icon::Gamepad,
        _ => Icon::Folder,
    }
}

fn state_icon(state: StateFilter) -> Icon {
    match state {
        StateFilter::Downloading => Icon::ArrowDown,
        StateFilter::Seeding => Icon::ArrowUp,
        StateFilter::Completed => Icon::Check,
        StateFilter::Stopped => Icon::Square,
        StateFilter::Active => Icon::Zap,
        StateFilter::Inactive => Icon::Clock,
        StateFilter::Errored => Icon::TriangleAlert,
    }
}

struct Sidebar<'a> {
    vm: &'a ViewModel,
    snapshot: &'a Snapshot,
    palette: &'a Palette,
    actions: &'a mut Vec<Action>,
    spring: Option<Resting>,
}

impl Sidebar<'_> {
    fn count(&self, matching: impl Fn(&Torrent) -> bool) -> usize {
        self.snapshot
            .torrents
            .iter()
            .filter(|t| matching(t))
            .count()
    }

    fn select(&mut self, filter: Filter) {
        self.actions.push(Action::SelectFilter(filter));
    }

    fn all(&mut self, ui: &mut Ui) {
        ui.add_space(2.0);
        let row = SidebarRow {
            icon: Some(Icon::Layers),
            title: ALL,
            selected: self.vm.filter == Filter::All,
            count: Some(self.snapshot.torrents.len()),
            ..SidebarRow::default()
        };
        if sidebar_row(ui, &row).clicked() {
            self.select(Filter::All);
        }
    }

    /// A section title that folds the rows under it. True while they show.
    fn section(&mut self, ui: &mut Ui, title: &str, default_open: bool, inside: bool) -> Section {
        let id = open_id(title, "");
        let stored = is_open(ui, id, default_open);
        let open = stored || inside;
        ui.add_space(space::M);
        let (rect, response) = ui.allocate_exact_size(
            Vec2::new(ui.available_width(), HEADING_HEIGHT),
            Sense::click(),
        );
        let label = title.to_owned();
        response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &label));
        if response.clicked() {
            set_open(ui, id, !stored);
        }
        let palette = self.palette;
        let lit = response.hovered();
        ui.painter().text(
            egui::pos2(rect.left() + space::S, rect.center().y),
            egui::Align2::LEFT_CENTER,
            title,
            theme::subheadline(),
            if lit { palette.secondary } else { palette.dim },
        );
        if lit || !open {
            let icon = if open {
                Icon::ChevronDown
            } else {
                Icon::ChevronRight
            };
            let center = egui::pos2(rect.right() - space::S - CHEVRON / 2.0, rect.center().y);
            icon.image(palette.dim, CHEVRON).paint_at(
                ui,
                egui::Rect::from_center_size(center, Vec2::splat(CHEVRON)),
            );
        }
        Section { open, id, response }
    }

    fn states(&mut self, ui: &mut Ui) {
        let chosen = match self.vm.filter {
            Filter::State(state) => Some(state),
            _ => None,
        };
        let rows: Vec<(StateFilter, usize)> = STATES
            .into_iter()
            .chain(chosen.filter(|state| !STATES.contains(state)))
            .map(|state| (state, self.count(|t| state.matches(t))))
            .filter(|(state, count)| *count > 0 || chosen == Some(*state))
            .collect();
        if rows.is_empty() || !self.section(ui, STATUS, true, chosen.is_some()).open {
            return;
        }
        for (state, count) in rows {
            let errored = state == StateFilter::Errored;
            let counted = errored || state == StateFilter::Downloading;
            let row = SidebarRow {
                icon: Some(state_icon(state)),
                title: state.label(),
                selected: chosen == Some(state),
                count: counted.then_some(count),
                danger: errored,
                ..SidebarRow::default()
            };
            if sidebar_row(ui, &row).clicked() {
                self.select(Filter::State(state));
            }
        }
    }

    fn categories(&mut self, ui: &mut Ui) {
        let inside = matches!(self.vm.filter, Filter::Category(_) | Filter::Uncategorized);
        let section = self.section(ui, CATEGORIES, true, inside);
        if let Some(dragged) = section.response.dnd_hover_payload::<DraggedCategory>()
            && !parent(&dragged.0).is_empty()
        {
            outline(ui, &section.response, self.palette);
            if let Some(dragged) = section.response.dnd_release_payload::<DraggedCategory>() {
                self.actions.push(Action::MoveCategory {
                    from: dragged.0.clone(),
                    parent: String::new(),
                });
            }
        }
        if !section.open {
            return;
        }
        for node in &self.snapshot.categories {
            self.category(ui, node, 0);
        }
        let count = self.count(|t| t.category.is_empty());
        if count == 0 && self.vm.filter != Filter::Uncategorized {
            return;
        }
        let row = SidebarRow {
            icon: Some(Icon::Folder),
            title: UNCATEGORIZED,
            selected: self.vm.filter == Filter::Uncategorized,
            ..SidebarRow::default()
        };
        let response = sidebar_row(ui, &row);
        if response.clicked() {
            self.select(Filter::Uncategorized);
        }
        self.drop_torrents(ui, &response, "");
    }

    fn category(&mut self, ui: &mut Ui, node: &CategoryNode, depth: usize) {
        let id = open_id(CATEGORIES, &node.path);
        let has_children = !node.children.is_empty();
        let open = has_children && is_open(ui, id, false);
        let chosen = match &self.vm.filter {
            Filter::Category(path) => Some(path.as_str()),
            _ => None,
        };
        let exact = chosen == Some(node.path.as_str());
        let hidden_inside = !open && chosen.is_some_and(|path| below(path, &node.path));
        let row = SidebarRow {
            icon: (depth == 0).then(|| category_icon(&node.name)),
            title: &node.name,
            selected: exact || hidden_inside,
            depth,
            fold: has_children.then_some(open),
            draggable: true,
            ..SidebarRow::default()
        };
        let response = sidebar_row(ui, &row);
        if has_children && fold_clicked(&response) {
            set_open(ui, id, !open);
        } else if response.clicked() {
            if has_children {
                set_open(ui, id, !(exact && open));
            }
            self.select(Filter::Category(node.path.clone()));
        }
        if response.drag_started() {
            response.dnd_set_drag_payload(DraggedCategory(node.path.clone()));
        }
        if response.dnd_hover_payload::<DraggedTorrents>().is_some() {
            self.rest_on(&response, has_children && !open, id);
        }
        self.drop_torrents(ui, &response, &node.path);
        if let Some(dragged) = response.dnd_hover_payload::<DraggedCategory>() {
            let from = dragged.0.as_str();
            let fits = from != node.path && !below(&node.path, from) && parent(from) != node.path;
            if fits {
                self.rest_on(&response, has_children && !open, id);
                outline(ui, &response, self.palette);
                if response.dnd_release_payload::<DraggedCategory>().is_some() {
                    set_open(ui, id, true);
                    self.actions.push(Action::MoveCategory {
                        from: from.to_owned(),
                        parent: node.path.clone(),
                    });
                }
            }
        }
        if open {
            for child in &node.children {
                self.category(ui, child, depth + 1);
            }
        }
    }

    fn rest_on(&mut self, response: &egui::Response, closed: bool, open: Id) {
        if closed {
            self.spring = Some(Resting {
                key: response.id,
                open,
            });
        }
    }

    fn drop_torrents(&mut self, ui: &Ui, response: &egui::Response, category: &str) {
        if response.dnd_hover_payload::<DraggedTorrents>().is_none() {
            return;
        }
        outline(ui, response, self.palette);
        if let Some(dragged) = response.dnd_release_payload::<DraggedTorrents>() {
            self.actions.push(Action::Op(Op::SetCategory {
                hashes: dragged.0.clone(),
                category: category.to_owned(),
            }));
        }
    }

    fn tags(&mut self, ui: &mut Ui) {
        if self.snapshot.tags.is_empty() {
            return;
        }
        let inside = matches!(self.vm.filter, Filter::Tag(_) | Filter::Untagged);
        let section = self.section(ui, TAGS, false, inside);
        if !section.open {
            if section
                .response
                .dnd_hover_payload::<DraggedTorrents>()
                .is_some()
            {
                outline(ui, &section.response, self.palette);
                self.rest_on(&section.response, true, section.id);
            }
            return;
        }
        for tag in &self.snapshot.tags {
            let row = SidebarRow {
                icon: Some(Icon::Tag),
                title: tag,
                selected: self.vm.filter == Filter::Tag(tag.clone()),
                ..SidebarRow::default()
            };
            let response = sidebar_row(ui, &row);
            if response.clicked() {
                self.select(Filter::Tag(tag.clone()));
            }
            if response.dnd_hover_payload::<DraggedTorrents>().is_some() {
                outline(ui, &response, self.palette);
                if let Some(dragged) = response.dnd_release_payload::<DraggedTorrents>() {
                    self.actions.push(Action::Op(Op::AddTags {
                        hashes: dragged.0.clone(),
                        tags: BTreeSet::from([tag.clone()]),
                    }));
                }
            }
        }
    }

    fn trackers(&mut self, ui: &mut Ui) {
        if self.snapshot.trackers.is_empty() {
            return;
        }
        let inside = matches!(self.vm.filter, Filter::Tracker(_));
        if !self.section(ui, TRACKERS, false, inside).open {
            return;
        }
        for (host, count) in &self.snapshot.trackers {
            let filter = Filter::Tracker(host.clone());
            let row = SidebarRow {
                icon: Some(Icon::Globe),
                title: host,
                selected: self.vm.filter == filter,
                count: Some(*count),
                ..SidebarRow::default()
            };
            if sidebar_row(ui, &row).clicked() {
                self.select(filter);
            }
        }
    }
}

struct Section {
    open: bool,
    id: Id,
    response: egui::Response,
}

/// Marks the row a drag can be dropped on.
fn outline(ui: &Ui, response: &egui::Response, palette: &Palette) {
    let round = f32::from(radius::CONTROL);
    ui.painter()
        .rect_filled(response.rect, round, palette.accent.gamma_multiply(0.3));
    ui.painter().rect_stroke(
        response.rect,
        round,
        Stroke::new(1.0, palette.accent),
        egui::StrokeKind::Inside,
    );
}
