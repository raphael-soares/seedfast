//! The bar on top: add, start, stop, delete, search and the window menu.

use egui::{Align, Frame, Layout, Margin, Ui};

use super::menu;
use super::widgets::{ButtonKind, button_with_icon, icon_button, inline_error, inline_field};
use super::{Action, ViewModel};
use crate::backend::Op;
use crate::icons::Icon;
use crate::theme::{self, space};

const SEARCH_WIDTH: f32 = 220.0;

pub const ADD: &str = "Add Torrent…";
pub const START: &str = "Start";
pub const STOP: &str = "Stop";
pub const DELETE: &str = "Delete…";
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
                .inner_margin(Margin::symmetric(12, 8)),
        )
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.x = space::S;
            ui.horizontal(|ui| controls(ui, vm, &mut actions));
            if let Some(error) = &vm.error {
                ui.add_space(space::XS);
                ui.horizontal(|ui| {
                    inline_error(ui, error);
                    if icon_button(ui, Icon::X, DISMISS).clicked() {
                        actions.push(Action::DismissError);
                    }
                });
            }
        });
    actions
}

fn controls(ui: &mut Ui, vm: &ViewModel, actions: &mut Vec<Action>) {
    let online = vm.menu().online;
    ui.add_enabled_ui(online, |ui| {
        if button_with_icon(ui, ButtonKind::Primary, Some(Icon::Plus), ADD).clicked() {
            actions.push(Action::OpenAdd);
        }
    });
    let selected: Vec<String> = vm.selection.iter().cloned().collect();
    ui.add_enabled_ui(online && !selected.is_empty(), |ui| {
        if icon_button(ui, Icon::Play, START).clicked() {
            actions.push(Action::Op(Op::Start(selected.clone())));
        }
        if icon_button(ui, Icon::Square, STOP).clicked() {
            actions.push(Action::Op(Op::Stop(selected.clone())));
        }
        if icon_button(ui, Icon::Trash, DELETE).clicked() {
            actions.push(Action::AskDelete(selected.clone()));
        }
    });
    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
        actions.extend(menu::app_menu(ui, vm.menu()));
        let mut text = vm.search.clone();
        if inline_field(ui, SEARCH, &mut text, SEARCH, SEARCH_WIDTH).changed() {
            actions.push(Action::Search(text));
        }
    });
}
