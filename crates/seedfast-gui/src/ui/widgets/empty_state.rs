use egui::{Align, Layout, RichText, Ui, Vec2};

use crate::icons::Icon;
use crate::theme::{self, size, space};

use super::{button_width, palette_of, primary_button, secondary_button};

const SPINNER: f32 = 16.0;

/// What a centred placeholder shows under its icon.
#[derive(Clone, Copy, Debug)]
pub struct EmptyState<'a> {
    pub icon: Icon,
    pub title: &'a str,
    pub text: Option<&'a str>,
    /// A caution under the text, in the warning colour.
    pub warning: Option<&'a str>,
    pub primary: Option<&'a str>,
    /// A second action beside the primary one.
    pub secondary: Option<&'a str>,
    /// Stands in for the buttons, under a spinner, while the action runs.
    pub busy: Option<&'a str>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EmptyStateChoice {
    Primary,
    Secondary,
}

/// A centred placeholder: icon, title, optional explanation and optional
/// action. Returns whether the action was clicked.
pub fn empty_state(
    ui: &mut Ui,
    icon: Icon,
    title: &str,
    text: Option<&str>,
    action: Option<&str>,
) -> bool {
    let state = EmptyState {
        icon,
        title,
        text,
        warning: None,
        primary: action,
        secondary: None,
        busy: None,
    };
    empty_state_with(ui, &state).is_some()
}

/// Returns the button that was clicked.
pub fn empty_state_with(ui: &mut Ui, state: &EmptyState<'_>) -> Option<EmptyStateChoice> {
    let palette = palette_of(ui);
    let mut choice = None;
    ui.with_layout(Layout::top_down(Align::Center), |ui| {
        ui.add_space(space::XXL);
        ui.add(state.icon.image(palette.dim, size::ICON_LARGE));
        ui.add_space(space::S);
        ui.label(
            RichText::new(state.title)
                .font(theme::title3())
                .color(palette.text),
        );
        if let Some(text) = state.text {
            ui.label(
                RichText::new(text)
                    .font(theme::callout())
                    .color(palette.secondary),
            );
        }
        if let Some(warning) = state.warning {
            ui.label(
                RichText::new(warning)
                    .font(theme::callout())
                    .color(palette.warning),
            );
        }
        if let Some(busy) = state.busy {
            ui.add_space(space::S);
            ui.add(egui::Spinner::new().size(SPINNER).color(palette.dim));
            ui.label(
                RichText::new(busy)
                    .font(theme::callout())
                    .color(palette.secondary),
            );
        } else if state.primary.is_some() || state.secondary.is_some() {
            ui.add_space(space::S);
            choice = buttons(ui, state.primary, state.secondary);
        }
        ui.add_space(space::XXL);
    });
    choice
}

/// The buttons side by side. A row has to know its width to sit in the
/// middle of a centred column, so the buttons are measured first.
fn buttons(
    ui: &mut Ui,
    primary: Option<&str>,
    secondary: Option<&str>,
) -> Option<EmptyStateChoice> {
    let gap = if primary.is_some() && secondary.is_some() {
        space::S
    } else {
        0.0
    };
    let width = primary.map_or(0.0, |label| button_width(ui, label))
        + secondary.map_or(0.0, |label| button_width(ui, label))
        + gap;
    let mut choice = None;
    ui.allocate_ui_with_layout(
        Vec2::new(width, size::CONTROL_HEIGHT),
        Layout::left_to_right(Align::Center),
        |ui| {
            ui.spacing_mut().item_spacing.x = gap;
            if let Some(label) = primary
                && primary_button(ui, label).clicked()
            {
                choice = Some(EmptyStateChoice::Primary);
            }
            if let Some(label) = secondary
                && secondary_button(ui, label).clicked()
            {
                choice = Some(EmptyStateChoice::Secondary);
            }
        },
    );
    choice
}
