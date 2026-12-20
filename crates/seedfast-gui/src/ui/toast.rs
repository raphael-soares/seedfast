//! The note at the foot of the window after a change that can be undone.

use egui::{Align2, Frame, Margin, RichText, Sense, Ui};

use super::Action;
use crate::theme::{self, radius, space};

pub const UNDO: &str = "Undo";

#[must_use]
pub fn show(ui: &mut Ui, text: &str) -> Vec<Action> {
    let palette = theme::palette(ui.ctx());
    let mut actions = Vec::new();
    egui::Area::new(egui::Id::new("seedfast-toast"))
        .order(egui::Order::Foreground)
        .anchor(Align2::CENTER_BOTTOM, egui::vec2(0.0, -40.0))
        .show(ui.ctx(), |ui| {
            Frame::new()
                .fill(palette.surface_active)
                .corner_radius(radius::PILL)
                .inner_margin(Margin::symmetric(14, 8))
                .shadow(egui::Shadow {
                    offset: [0, 6],
                    blur: 28,
                    spread: 0,
                    color: palette.shadow,
                })
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = space::M;
                        ui.label(RichText::new(text).font(theme::body()).color(palette.text));
                        let undo = ui.add(
                            egui::Label::new(
                                RichText::new(UNDO)
                                    .font(theme::headline())
                                    .color(palette.accent),
                            )
                            .selectable(false)
                            .sense(Sense::click()),
                        );
                        if undo
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .clicked()
                        {
                            actions.push(Action::Undo);
                        }
                    });
                });
        });
    actions
}
