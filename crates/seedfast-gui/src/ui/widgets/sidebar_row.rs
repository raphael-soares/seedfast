use egui::{Sense, Stroke, Ui, Vec2};

use crate::icons::Icon;
use crate::theme::{self, radius, size, space};

use super::{focus_ring, paint_icon, palette_of};

#[derive(Debug, Default)]
pub struct SidebarRow<'a> {
    /// Without one a top-level row keeps the slot empty, so titles line up;
    /// a row below another starts at its indent.
    pub icon: Option<Icon>,
    pub title: &'a str,
    /// Metadata line under the title. With it the row is 44 high,
    /// otherwise 30.
    pub subtitle: Option<&'a str>,
    pub selected: bool,
    /// How many torrents the row stands for, at the trailing edge.
    pub count: Option<usize>,
    /// Child rows sit one step to the right, as in a tree.
    pub depth: usize,
    /// Icon and count in the danger colour.
    pub danger: bool,
    /// For a row with rows below it: whether they show. The chevron at the
    /// trailing edge appears on hover and stays while they are hidden.
    pub fold: Option<bool>,
    /// The row can be dragged.
    pub draggable: bool,
}

/// How far each tree level moves right.
const INDENT: f32 = 14.0;
const CHEVRON: f32 = 12.0;
/// The chevron's click area, from the trailing edge.
const CHEVRON_SLOT: f32 = 26.0;

/// A selectable sidebar entry. The title is its accessible name.
pub fn sidebar_row(ui: &mut Ui, row: &SidebarRow<'_>) -> egui::Response {
    let palette = palette_of(ui);
    let height = if row.subtitle.is_some() {
        size::LIST_ROW_HEIGHT
    } else {
        size::SIDEBAR_ROW_HEIGHT
    };
    let sense = if row.draggable {
        Sense::click_and_drag()
    } else {
        Sense::click()
    };
    let (rect, response) = ui.allocate_exact_size(Vec2::new(ui.available_width(), height), sense);
    let label = accessible_label(row);
    response.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::WidgetType::SelectableLabel,
            ui.is_enabled(),
            row.selected,
            &label,
        )
    });
    if ui.is_rect_visible(rect) {
        let round = f32::from(radius::CONTROL);
        if row.selected {
            ui.painter()
                .rect_filled(rect, round, palette.accent.gamma_multiply(0.22));
        } else if response.hovered() {
            ui.painter().rect_filled(rect, round, palette.surface_hover);
        }
        let lit = row.selected;
        let mut inner = rect.shrink2(Vec2::new(space::S, 0.0));
        paint_guides(ui, rect, inner.left(), row.depth);
        #[allow(clippy::cast_precision_loss)] // a nesting depth of a few levels
        let indent = row.depth as f32 * INDENT;
        inner.min.x += indent;
        let quiet = if row.danger {
            palette.danger
        } else {
            palette.dim
        };
        let count = row.count.map(|count| {
            ui.painter()
                .layout_no_wrap(count.to_string(), theme::subheadline(), quiet)
        });
        let text_x = match row.icon {
            Some(icon) => {
                let tint = if row.danger {
                    palette.danger
                } else if lit {
                    palette.accent
                } else {
                    palette.dim
                };
                paint_icon(
                    ui,
                    icon,
                    egui::pos2(inner.left() + size::ICON / 2.0, rect.center().y),
                    size::ICON,
                    tint,
                );
                inner.left() + size::ICON + 10.0
            }
            None if row.depth == 0 => inner.left() + size::ICON + 10.0,
            None => inner.left() + space::XS,
        };
        let mut trailing = count
            .as_ref()
            .map_or(0.0, |galley| galley.size().x + space::S);
        if let Some(open) = row.fold {
            trailing += CHEVRON + space::S;
            if !open || response.hovered() {
                let icon = [Icon::ChevronRight, Icon::ChevronDown][usize::from(open)];
                let x = inner.right() - trailing + space::S + CHEVRON / 2.0;
                let center = egui::pos2(x, rect.center().y);
                paint_icon(ui, icon, center, CHEVRON, palette.dim);
            }
        }
        let text_width = (inner.right() - trailing - text_x).max(0.0);
        let ink = if lit { palette.text } else { palette.secondary };
        paint_text(
            ui,
            row,
            egui::pos2(text_x, rect.center().y),
            text_width,
            ink,
        );
        if let Some(count) = count {
            let pos = egui::pos2(
                inner.right() - count.size().x,
                rect.center().y - count.size().y / 2.0,
            );
            ui.painter().galley(pos, count, quiet);
        }
    }
    focus_ring(ui, &response, radius::CONTROL);
    response
}

/// One line per level above the row, joined to the row before it.
#[allow(clippy::cast_precision_loss)] // a nesting depth of a few levels
fn paint_guides(ui: &Ui, rect: egui::Rect, left: f32, depth: usize) {
    let palette = palette_of(ui);
    let gap = ui.spacing().item_spacing.y;
    for level in 0..depth {
        ui.painter().vline(
            left + level as f32 * INDENT + size::ICON / 2.0,
            (rect.top() - gap)..=rect.bottom(),
            Stroke::new(1.0, palette.outline),
        );
    }
}

/// The title, with the subtitle under it, centred on `left_center.y`.
fn paint_text(
    ui: &Ui,
    row: &SidebarRow<'_>,
    left_center: egui::Pos2,
    width: f32,
    ink: egui::Color32,
) {
    let palette = palette_of(ui);
    let (x, y) = (left_center.x, left_center.y);
    let title = truncated(ui.painter(), row.title, theme::body(), ink, width);
    let title_height = title.size().y;
    let Some(subtitle) = row.subtitle else {
        ui.painter()
            .galley(egui::pos2(x, y - title_height / 2.0), title, ink);
        return;
    };
    let sub = truncated(
        ui.painter(),
        subtitle,
        theme::subheadline(),
        palette.secondary,
        width,
    );
    let top = y - (title_height + sub.size().y + 2.0) / 2.0;
    ui.painter().galley(egui::pos2(x, top), title, ink);
    ui.painter().galley(
        egui::pos2(x, top + title_height + 2.0),
        sub,
        palette.secondary,
    );
}

/// The click landed on the chevron of a row with `fold` set: the rows below
/// show or hide and the row itself is not chosen.
#[must_use]
pub fn fold_clicked(response: &egui::Response) -> bool {
    response.clicked()
        && response
            .interact_pointer_pos()
            .is_some_and(|pos| pos.x >= response.rect.right() - CHEVRON_SLOT)
}

/// `<title>, <count>, <subtitle>`: the text painted around the title would
/// otherwise be invisible to screen readers.
fn accessible_label(row: &SidebarRow<'_>) -> String {
    let count = row.count.map(|count| count.to_string());
    [
        Some(row.title.to_owned()),
        count,
        row.subtitle.map(str::to_owned),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>()
    .join(", ")
}

/// One line of text that ends in an ellipsis when it is wider than `width`.
fn truncated(
    painter: &egui::Painter,
    text: &str,
    font: egui::FontId,
    color: egui::Color32,
    width: f32,
) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_owned(), font, color);
    job.wrap = egui::text::TextWrapping::truncate_at_width(width);
    painter.layout_job(job)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Whether the text was cut, and how wide the line came out.
    fn laid_out(text: &str, width: f32) -> (bool, f32) {
        let ctx = egui::Context::default();
        let mut result = (false, 0.0);
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            let galley = truncated(
                ui.painter(),
                text,
                egui::FontId::proportional(13.0),
                egui::Color32::WHITE,
                width,
            );
            result = (galley.elided, galley.size().x);
        });
        output.textures_delta.clear();
        result
    }

    #[test]
    fn a_title_wider_than_the_row_is_cut_with_an_ellipsis_inside_the_width() {
        let (elided, width) = laid_out("A very long category name that cannot possibly fit", 80.0);

        assert!(elided);
        assert!(width <= 80.5, "{width}");
    }

    #[test]
    fn a_title_that_fits_is_left_alone() {
        let (elided, _) = laid_out("Notes", 200.0);

        assert!(!elided);
    }
}
