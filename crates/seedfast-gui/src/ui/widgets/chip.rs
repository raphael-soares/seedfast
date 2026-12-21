use egui::{Rect, Sense, Ui, Vec2, WidgetInfo, WidgetType};

use crate::icons::Icon;
use crate::theme::{self, radius};

use super::{focus_ring, paint_icon, palette_of};

const PADDING_X: f32 = 8.0;
const PADDING_Y: f32 = 3.0;
const REMOVE_ICON: f32 = 10.0;
const REMOVE_GAP: f32 = 4.0;

/// A small filled pill for a fact about what it sits next to, such as the
/// mode of a sync. It is a tag, not a control: no outline, smaller text than
/// a button and shorter than one. Drawn at its text's size, because a frame
/// inside a centred horizontal layout stretches to the row's height.
pub fn chip(ui: &mut Ui, text: &str) -> egui::Response {
    pill(ui, text, 0.0).1
}

/// A [`chip`] with an x at its end; true when the x was clicked. `remove` is
/// the x's tooltip and accessible name.
pub fn removable_chip(ui: &mut Ui, text: &str, remove: &str) -> bool {
    let (rect, response) = pill(ui, text, REMOVE_GAP + REMOVE_ICON);
    let center = egui::pos2(
        rect.right() - PADDING_X - REMOVE_ICON / 2.0,
        rect.center().y,
    );
    let left = center.x - REMOVE_ICON / 2.0 - REMOVE_GAP;
    let hit = Rect::from_min_max(egui::pos2(left, rect.top()), rect.max);
    let x = ui.interact(hit, response.id.with("remove"), Sense::click());
    x.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, remove));
    let palette = palette_of(ui);
    let color = if x.hovered() || x.has_focus() {
        palette.text
    } else {
        palette.dim
    };
    paint_icon(ui, Icon::X, center, REMOVE_ICON, color);
    focus_ring(ui, &x, radius::PILL);
    x.on_hover_text(remove).clicked()
}

/// The pill and its text, with `trailing` points of room after the text.
fn pill(ui: &mut Ui, text: &str, trailing: f32) -> (Rect, egui::Response) {
    let palette = palette_of(ui);
    let galley =
        ui.painter()
            .layout_no_wrap(text.to_owned(), theme::subheadline(), palette.secondary);
    let size = galley.size() + Vec2::new(2.0 * PADDING_X + trailing, 2.0 * PADDING_Y);
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        painter.rect_filled(rect, radius::PILL, palette.surface_active);
        painter.galley(
            rect.min + Vec2::new(PADDING_X, PADDING_Y),
            galley,
            palette.secondary,
        );
    }
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Label, true, text));
    (rect, response)
}
