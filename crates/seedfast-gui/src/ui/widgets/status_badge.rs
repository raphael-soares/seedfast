use egui::{RichText, Ui};
use seedfast_core::model::State;

use crate::icons::state_icon;
use crate::theme::{self, size, space};

use super::palette_of;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BadgeSize {
    /// Icon only; the state's words are the tooltip.
    Compact,
    Regular,
}

/// A torrent state's icon and words in its tone. Colour is never the only
/// signal.
pub fn status_badge(ui: &mut Ui, state: State, badge: BadgeSize) -> egui::Response {
    let palette = palette_of(ui);
    let color = theme::tone(&palette, theme::state_tone(state));
    let text = state.label();
    let icon = state_icon(state);
    match badge {
        BadgeSize::Compact => {
            let response = ui.add(icon.image(color, size::ICON));
            response.widget_info(|| {
                egui::WidgetInfo::labeled(egui::WidgetType::Image, ui.is_enabled(), text)
            });
            response.on_hover_text(text)
        }
        BadgeSize::Regular => {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = space::S - 2.0;
                ui.add(icon.image(color, size::ICON));
                ui.label(RichText::new(text).font(theme::body()).color(color));
            })
            .response
        }
    }
}
