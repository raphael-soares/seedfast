//! The bar above the list: what the list shows, the search and the add
//! button.

use egui::{Align, Frame, Label, Layout, Margin, RichText, Ui};
use seedfast_core::model::Filter;

use super::sidebar;
use super::widgets::{icon_button, inline_error, inline_field};
use super::{Action, ViewModel};
use crate::icons::Icon;
use crate::theme::{self, space};

const SEARCH_WIDTH: f32 = 180.0;
const HEIGHT: f32 = 48.0;

pub const ADD: &str = "Add Torrent…";
pub const SEARCH: &str = "Search";
pub const DISMISS: &str = "Dismiss";

#[must_use]
pub fn show(ui: &mut Ui, vm: &ViewModel) -> Vec<Action> {
    let palette = theme::palette(ui.ctx());
    let mut actions = Vec::new();
    egui::Panel::top("seedfast-toolbar")
        .show_separator_line(true)
        .frame(
            Frame::new()
                .fill(palette.window)
                .inner_margin(Margin::symmetric(12, 0)),
        )
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.x = space::S;
            ui.allocate_ui_with_layout(
                egui::vec2(ui.available_width(), HEIGHT),
                Layout::left_to_right(Align::Center),
                |ui| controls(ui, vm, &mut actions),
            );
            if let Some(error) = &vm.error {
                ui.horizontal(|ui| {
                    inline_error(ui, error);
                    if icon_button(ui, Icon::X, DISMISS).clicked() {
                        actions.push(Action::DismissError);
                    }
                });
                ui.add_space(space::S);
            }
        });
    actions
}

/// What the list shows, in the words of the sidebar row that chose it.
#[must_use]
pub fn title(filter: &Filter) -> &str {
    match filter {
        Filter::All => sidebar::ALL,
        Filter::Category(path) => path.rsplit('/').next().unwrap_or(path),
        Filter::Uncategorized => sidebar::UNCATEGORIZED,
        Filter::State(state) => state.label(),
        Filter::Tag(tag) => tag,
        Filter::Untagged => "Untagged",
        Filter::Tracker(host) => host,
    }
}

fn controls(ui: &mut Ui, vm: &ViewModel, actions: &mut Vec<Action>) {
    let palette = theme::palette(ui.ctx());
    let online = vm.menu().online;
    ui.add_space(space::S);
    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
        ui.add_enabled_ui(online, |ui| {
            if icon_button(ui, Icon::Plus, ADD).clicked() {
                actions.push(Action::OpenAdd);
            }
        });
        let mut text = vm.search.clone();
        if inline_field(ui, SEARCH, &mut text, SEARCH, SEARCH_WIDTH).changed() {
            actions.push(Action::Search(text));
        }
        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
            ui.add(
                Label::new(
                    RichText::new(title(&vm.filter))
                        .font(theme::headline())
                        .color(palette.text),
                )
                .truncate(),
            );
        });
    });
}
