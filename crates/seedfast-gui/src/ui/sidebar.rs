//! The filters on the left: categories up front, states, tags and trackers
//! under "Advanced".

use egui::{Frame, Id, Margin, RichText, Ui};
use seedfast_core::model::{CategoryNode, Filter, StateFilter, Torrent};

use super::widgets::{SidebarRow, sidebar_row};
use super::{Action, ViewModel};
use crate::gui_state::{SIDEBAR_MAX_WIDTH, SIDEBAR_MIN_WIDTH};
use crate::icons::Icon;
use crate::snapshot::Snapshot;
use crate::theme::{self, space};

/// Width changes smaller than this are layout rounding, not a drag.
const RESIZE_SLACK: f32 = 1.0;

pub const ALL: &str = "All";
pub const UNCATEGORIZED: &str = "Uncategorized";
pub const UNTAGGED: &str = "Untagged";
pub const ADVANCED: &str = "Advanced";

#[must_use]
pub fn show(ui: &mut Ui, vm: &ViewModel) -> Vec<Action> {
    let palette = theme::palette(ui.ctx());
    let mut actions = Vec::new();
    let Some(snapshot) = vm.snapshot.as_deref() else {
        return actions;
    };
    let panel = egui::Panel::left("seedfast-sidebar")
        .resizable(true)
        .default_size(vm.sidebar_width)
        .size_range(SIDEBAR_MIN_WIDTH..=SIDEBAR_MAX_WIDTH)
        .show_separator_line(false)
        .frame(
            Frame::new()
                .fill(palette.panel)
                .inner_margin(Margin::same(12)),
        );
    let response = panel.show(ui, |ui| {
        egui::ScrollArea::vertical().show(ui, |ui| {
            let mut sidebar = Sidebar {
                vm,
                snapshot,
                actions: &mut actions,
            };
            sidebar.all(ui);
            sidebar.categories(ui);
            sidebar.advanced(ui);
        });
    });
    let width = response.response.rect.width();
    let dragging = ui.input(|input| input.pointer.any_down());
    if !dragging && (width - vm.sidebar_width).abs() > RESIZE_SLACK {
        actions.push(Action::ResizeSidebar(width));
    }
    actions
}

struct Sidebar<'a> {
    vm: &'a ViewModel,
    snapshot: &'a Snapshot,
    actions: &'a mut Vec<Action>,
}

impl Sidebar<'_> {
    fn row(
        &mut self,
        ui: &mut Ui,
        icon: Icon,
        title: &str,
        count: usize,
        depth: usize,
        filter: Filter,
    ) {
        let row = SidebarRow {
            icon,
            title,
            subtitle: None,
            selected: self.vm.filter == filter,
            count: Some(count),
            depth,
        };
        if sidebar_row(ui, &row).clicked() {
            self.actions.push(Action::SelectFilter(filter));
        }
    }

    fn count(&self, matching: impl Fn(&Torrent) -> bool) -> usize {
        self.snapshot
            .torrents
            .iter()
            .filter(|t| matching(t))
            .count()
    }

    fn all(&mut self, ui: &mut Ui) {
        let count = self.snapshot.torrents.len();
        self.row(ui, Icon::Inbox, ALL, count, 0, Filter::All);
    }

    fn categories(&mut self, ui: &mut Ui) {
        heading(ui, "Categories");
        for node in &self.snapshot.categories {
            self.category(ui, node, 0);
        }
        let count = self.count(|t| t.category.is_empty());
        self.row(
            ui,
            Icon::Folder,
            UNCATEGORIZED,
            count,
            0,
            Filter::Uncategorized,
        );
    }

    fn category(&mut self, ui: &mut Ui, node: &CategoryNode, depth: usize) {
        self.row(
            ui,
            Icon::Folder,
            &node.name,
            node.count,
            depth,
            Filter::Category(node.path.clone()),
        );
        for child in &node.children {
            self.category(ui, child, depth + 1);
        }
    }

    fn advanced(&mut self, ui: &mut Ui) {
        ui.add_space(space::M);
        let id = Id::new("seedfast-sidebar-advanced");
        let stored = ui
            .data_mut(|data| data.get_persisted::<bool>(id))
            .unwrap_or(false);
        let inside = !matches!(
            self.vm.filter,
            Filter::All | Filter::Category(_) | Filter::Uncategorized
        );
        let open = stored || inside;
        let header = SidebarRow {
            icon: if open {
                Icon::ChevronDown
            } else {
                Icon::ChevronRight
            },
            title: ADVANCED,
            subtitle: None,
            selected: false,
            count: None,
            depth: 0,
        };
        if sidebar_row(ui, &header).clicked() {
            ui.data_mut(|data| data.insert_persisted(id, !stored));
        }
        if !open {
            return;
        }
        self.states(ui);
        self.tags(ui);
        self.trackers(ui);
    }

    fn states(&mut self, ui: &mut Ui) {
        heading(ui, "States");
        for state in StateFilter::ALL {
            let count = self.count(|t| state.matches(t));
            self.row(
                ui,
                state_icon(state),
                state.label(),
                count,
                0,
                Filter::State(state),
            );
        }
    }

    fn tags(&mut self, ui: &mut Ui) {
        heading(ui, "Tags");
        for tag in &self.snapshot.tags {
            let count = self.count(|t| t.tags.contains(tag));
            self.row(ui, Icon::Tag, tag, count, 0, Filter::Tag(tag.clone()));
        }
        let count = self.count(|t| t.tags.is_empty());
        self.row(ui, Icon::Tags, UNTAGGED, count, 0, Filter::Untagged);
    }

    fn trackers(&mut self, ui: &mut Ui) {
        if self.snapshot.trackers.is_empty() {
            return;
        }
        heading(ui, "Trackers");
        for (host, count) in &self.snapshot.trackers {
            self.row(
                ui,
                Icon::Globe,
                host,
                *count,
                0,
                Filter::Tracker(host.clone()),
            );
        }
    }
}

fn state_icon(state: StateFilter) -> Icon {
    match state {
        StateFilter::Downloading => Icon::ArrowDown,
        StateFilter::Seeding => Icon::ArrowUp,
        StateFilter::Completed => Icon::Check,
        StateFilter::Stopped => Icon::Pause,
        StateFilter::Active => Icon::Zap,
        StateFilter::Inactive => Icon::Clock,
        StateFilter::Errored => Icon::CircleAlert,
    }
}

fn heading(ui: &mut Ui, title: &str) {
    let palette = theme::palette(ui.ctx());
    ui.add_space(space::S);
    ui.horizontal(|ui| {
        ui.add_space(space::S);
        ui.label(
            RichText::new(title)
                .font(theme::subheadline())
                .color(palette.dim),
        );
    });
    ui.add_space(2.0);
}
