//! The bar above the list: what the list shows, the search and the add
//! button.

use egui::{Align, Frame, Id, Key, Label, Layout, Margin, Modifiers, RichText, Ui};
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
pub const OPEN_SEARCH: &str = SEARCH;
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
        search(ui, vm, actions);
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

/// Where the search stands between frames. `Opening` is an open field that
/// has yet to take the keyboard.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Search {
    Button,
    Opening,
    Open,
}

/// A button until it is clicked, Ctrl+F is pressed or a letter or digit is
/// typed with the keyboard free; a field from then on, for as long as it
/// holds the keyboard or a text.
fn search(ui: &mut Ui, vm: &ViewModel, actions: &mut Vec<Action>) {
    let id = Id::new("seedfast-search");
    let mut state = ui
        .data(|data| data.get_temp::<Search>(id))
        .unwrap_or(Search::Button);
    let mut text = vm.search.clone();
    if !vm.covered() {
        if ui.input_mut(|input| input.consume_key(Modifiers::COMMAND, Key::F)) {
            state = Search::Opening;
        } else if let Some(typed) = typed(ui) {
            text.push_str(&typed);
            actions.push(Action::Search(text.clone()));
            state = Search::Opening;
        }
    }
    if state == Search::Button && text.is_empty() {
        if icon_button(ui, Icon::Search, OPEN_SEARCH).clicked() {
            state = Search::Opening;
            ui.ctx().request_repaint();
        }
    } else {
        let field = inline_field(ui, SEARCH, &mut text, SEARCH, SEARCH_WIDTH);
        if field.changed() {
            actions.push(Action::Search(text.clone()));
        }
        if state == Search::Opening {
            field.request_focus();
        }
        let escaped = field.lost_focus() && ui.input(|input| input.key_pressed(Key::Escape));
        if escaped && !text.is_empty() {
            actions.push(Action::Search(String::new()));
        }
        state = if escaped || (text.is_empty() && !field.has_focus()) {
            Search::Button
        } else {
            Search::Open
        };
    }
    ui.data_mut(|data| data.insert_temp(id, state));
}

/// What was typed this frame while no widget had the keyboard, when it
/// starts with a letter or a digit.
fn typed(ui: &Ui) -> Option<String> {
    if ui.memory(|memory| memory.focused().is_some()) {
        return None;
    }
    let text: String = ui.input(|input| {
        input
            .events
            .iter()
            .filter_map(|event| match event {
                egui::Event::Text(text) => Some(text.as_str()),
                _ => None,
            })
            .collect()
    });
    text.starts_with(char::is_alphanumeric).then_some(text)
}
