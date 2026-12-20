//! The log as a panel under the list: what the engine and the app did,
//! newest last, following the end while the user has not scrolled away.

use egui::{Color32, Frame, Margin, RichText, ScrollArea, Ui};
use jiff::tz::TimeZone;

use super::widgets::icon_button;
use super::{Action, LogLevel, LogLine};
use crate::icons::Icon;
use crate::theme::{self, Palette, space};

pub const TITLE: &str = "Log";
pub const HIDE: &str = "Hide Log";

const ROW_HEIGHT: f32 = 20.0;
const DEFAULT_HEIGHT: f32 = 180.0;
const MIN_HEIGHT: f32 = 90.0;
const MAX_HEIGHT: f32 = 420.0;
const TIME_WIDTH: f32 = 64.0;

#[must_use]
pub fn show(ui: &mut Ui, lines: &[LogLine]) -> Vec<Action> {
    let palette = theme::palette(ui.ctx());
    let mut actions = Vec::new();
    egui::Panel::bottom("seedfast-log")
        .resizable(true)
        .default_size(DEFAULT_HEIGHT)
        .size_range(MIN_HEIGHT..=MAX_HEIGHT)
        .show_separator_line(true)
        .frame(
            Frame::new()
                .fill(palette.panel)
                .inner_margin(Margin::symmetric(12, 8)),
        )
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(TITLE)
                        .font(theme::headline())
                        .color(palette.text),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if icon_button(ui, Icon::X, HIDE).clicked() {
                        actions.push(Action::ToggleLog);
                    }
                });
            });
            ui.add_space(space::XS);
            ScrollArea::vertical()
                .auto_shrink([false, false])
                .stick_to_bottom(true)
                .show_rows(ui, ROW_HEIGHT, lines.len(), |ui, range| {
                    for line in &lines[range] {
                        row(ui, &palette, line);
                    }
                });
        });
    actions
}

fn row(ui: &mut Ui, palette: &Palette, line: &LogLine) {
    let (icon, tint, name) = level(palette, line.level);
    ui.allocate_ui_with_layout(
        egui::vec2(ui.available_width(), ROW_HEIGHT),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.spacing_mut().item_spacing.x = space::S;
            let time = line
                .at
                .to_zoned(TimeZone::system())
                .strftime("%H:%M:%S")
                .to_string();
            ui.add_sized(
                [TIME_WIDTH, ROW_HEIGHT],
                egui::Label::new(
                    RichText::new(time)
                        .font(theme::monospace())
                        .color(palette.dim),
                ),
            );
            ui.add(icon.image(tint, 14.0)).on_hover_text(name);
            ui.add(
                egui::Label::new(
                    RichText::new(&line.text)
                        .font(theme::callout())
                        .color(palette.text),
                )
                .truncate(),
            );
        },
    );
}

fn level(palette: &Palette, level: LogLevel) -> (Icon, Color32, &'static str) {
    match level {
        LogLevel::Info => (Icon::ChevronRight, palette.secondary, "Info"),
        LogLevel::Warning => (Icon::TriangleAlert, palette.warning, "Warning"),
        LogLevel::Error => (Icon::CircleAlert, palette.danger, "Error"),
    }
}
