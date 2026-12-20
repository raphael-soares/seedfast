use egui::{
    Align, Context, CornerRadius, Id, Layout, Margin, Order, Rect, RichText, Sense, Stroke, Ui,
    UiBuilder, Vec2,
};

use crate::icons::Icon;
use crate::theme::{self, radius, size, space};

use super::icon_button;
use super::modal::{escape_pressed, take_focus_once};

/// How a dialog is laid out.
#[derive(Clone, Copy, Debug)]
pub struct DialogFrame {
    /// The frame's size on a large window; it shrinks to fit a small one.
    pub max_size: Vec2,
    pub header_height: f32,
    /// The content area scrolls as a whole. Without it the body gets the
    /// padded area and scrolls itself, for lists that draw only the rows in
    /// view.
    pub body_scrolls: bool,
}

impl Default for DialogFrame {
    fn default() -> Self {
        Self {
            max_size: Vec2::new(size::DIALOG_MAX[0], size::DIALOG_MAX[1]),
            header_height: size::LIST_ROW_HEIGHT,
            body_scrolls: true,
        }
    }
}

/// A modal dialog over the whole window: a dimmed backdrop, a centered frame
/// with a title header, a sidebar and a scrolling content area. Returns
/// `true` when the user asked to close it this frame (Close, a click outside
/// the frame, Esc). The last two do nothing while `modal_above` is set (a
/// sheet or an alert covers the dialog) or a popup is open.
pub fn dialog(
    ctx: &Context,
    id: &str,
    title: &str,
    modal_above: bool,
    sidebar: impl FnOnce(&mut Ui),
    body: impl FnOnce(&mut Ui),
) -> bool {
    let palette = theme::palette(ctx);
    dialog_with_header(
        ctx,
        id,
        &DialogFrame::default(),
        modal_above,
        |ui| {
            header_row(ui, size::LIST_ROW_HEIGHT, |ui| {
                ui.label(
                    RichText::new(title)
                        .font(theme::headline())
                        .color(palette.text),
                );
            })
        },
        sidebar,
        body,
    )
}

/// [`dialog`] with the header drawn by the caller. `header` fills the top
/// `frame.header_height` points, inset from the sides, and returns whether
/// its Close button was clicked.
pub fn dialog_with_header(
    ctx: &Context,
    id: &str,
    frame: &DialogFrame,
    modal_above: bool,
    header: impl FnOnce(&mut Ui) -> bool,
    sidebar: impl FnOnce(&mut Ui),
    body: impl FnOnce(&mut Ui),
) -> bool {
    let palette = theme::palette(ctx);
    let id = Id::new(("seedfast-dialog", id));
    let screen = ctx.content_rect();
    let frame_size = Vec2::new(
        (screen.width() - size::WINDOW_MARGIN * 2.0).clamp(0.0, frame.max_size.x),
        (screen.height() - size::WINDOW_MARGIN * 2.0).clamp(0.0, frame.max_size.y),
    );
    let frame_rect = Rect::from_center_size(screen.center(), frame_size);
    let popup_open = egui::Popup::is_any_open(ctx);
    take_focus_once(ctx, id);

    let mut close = false;
    egui::Area::new(id.with("panel"))
        .order(Order::Middle)
        .fixed_pos(screen.min)
        .show(ctx, |ui| {
            let (backdrop_rect, backdrop) =
                ui.allocate_exact_size(screen.size(), Sense::click_and_drag());
            ui.painter().rect_filled(backdrop_rect, 0.0, palette.shadow);
            let outside = backdrop
                .interact_pointer_pos()
                .is_some_and(|pos| !frame_rect.contains(pos));
            close |= backdrop.clicked() && outside && !modal_above && !popup_open;

            let mut frame_ui = ui.new_child(UiBuilder::new().max_rect(frame_rect));
            egui::Frame::new()
                .fill(palette.window)
                .stroke(Stroke::new(1.0, palette.outline))
                .corner_radius(radius::WINDOW)
                .shadow(egui::epaint::Shadow {
                    offset: [0, 6],
                    blur: 24,
                    spread: 0,
                    color: palette.shadow,
                })
                .show(&mut frame_ui, |ui| {
                    let inner = ui.max_rect();
                    ui.set_min_size(inner.size());
                    close |= contents(ui, inner, frame, header, sidebar, body);
                });
        });

    close || (!modal_above && !popup_open && escape_pressed(ctx))
}

/// A header line: `left` from the start, the Close button at the end. Returns
/// whether Close was clicked.
pub fn header_row(ui: &mut Ui, height: f32, left: impl FnOnce(&mut Ui)) -> bool {
    let mut close = false;
    ui.allocate_ui_with_layout(
        Vec2::new(ui.available_width(), height),
        Layout::right_to_left(Align::Center),
        |ui| {
            close = icon_button(ui, Icon::X, "Close").clicked();
            ui.with_layout(Layout::left_to_right(Align::Center), left);
        },
    );
    close
}

/// Header, sidebar and content inside `inner`. Returns whether Close was
/// clicked.
fn contents(
    ui: &mut Ui,
    inner: Rect,
    frame: &DialogFrame,
    header: impl FnOnce(&mut Ui) -> bool,
    sidebar: impl FnOnce(&mut Ui),
    body: impl FnOnce(&mut Ui),
) -> bool {
    let palette = theme::palette(ui.ctx());
    let line = Stroke::new(1.0, palette.outline);
    let (header_rect, rest) = {
        let mut header = inner;
        header.set_height(frame.header_height.min(inner.height()));
        let mut rest = inner;
        rest.min.y = header.max.y;
        (header, rest)
    };
    let mut sidebar_rect = rest;
    sidebar_rect.set_width(size::DIALOG_SIDEBAR.min(rest.width()));
    let mut content_rect = rest;
    content_rect.min.x = sidebar_rect.max.x;

    let mut header_ui = ui.new_child(
        UiBuilder::new()
            .max_rect(header_rect.shrink2(Vec2::new(space::L, 0.0)))
            .layout(Layout::top_down(Align::Min)),
    );
    let close = header(&mut header_ui);
    ui.painter()
        .hline(inner.x_range(), header_rect.bottom() - 0.5, line);

    ui.painter().rect_filled(
        sidebar_rect,
        CornerRadius {
            sw: radius::WINDOW - 1,
            ..CornerRadius::ZERO
        },
        palette.panel,
    );
    ui.painter()
        .vline(sidebar_rect.right() - 0.5, sidebar_rect.y_range(), line);
    let mut sidebar_ui = ui.new_child(
        UiBuilder::new()
            .max_rect(sidebar_rect.shrink(space::M))
            .layout(Layout::top_down(Align::Min)),
    );
    sidebar_ui.spacing_mut().item_spacing.y = 2.0;
    sidebar(&mut sidebar_ui);

    if frame.body_scrolls {
        let mut content_ui = ui.new_child(UiBuilder::new().max_rect(content_rect));
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(&mut content_ui, |ui| {
                egui::Frame::new()
                    .inner_margin(Margin::from(space::XL))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.spacing_mut().item_spacing.y = space::M;
                        body(ui);
                    });
            });
    } else {
        let mut content_ui = ui.new_child(
            UiBuilder::new()
                .max_rect(content_rect.shrink(space::XL))
                .layout(Layout::top_down(Align::Min)),
        );
        content_ui.spacing_mut().item_spacing.y = space::M;
        body(&mut content_ui);
    }
    close
}
