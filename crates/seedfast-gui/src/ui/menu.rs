//! Popup menus: the rows they share and the window's own menu.

use egui::{Frame, Margin, PopupCloseBehavior, Sense, Ui, Vec2};

use super::Action;
use super::widgets::icon_button;
use crate::backend::Op;
use crate::icons::Icon;
use crate::theme::{self, Palette, radius};

const MENU_WIDTH: f32 = 220.0;
const MENU_ROW_HEIGHT: f32 = 28.0;
const MENU_ICON_GAP: f32 = 8.0;

/// The tooltip and accessible name of the window menu's button.
pub const APP_MENU: &str = "seedfast Menu";

/// How a row looks and whether it answers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Normal,
    Danger,
    /// Shown but unavailable: a menu keeps its rows instead of hiding them.
    Disabled,
}

/// The popup that opens from `button`, with `rows` inside.
pub fn popup(button: &egui::Response, palette: &Palette, rows: impl FnOnce(&mut Ui)) {
    opened_by(button, palette).show(rows);
}

/// Like [`popup`], open until a click lands outside it: for rows with a
/// field among them, which a click must not close.
pub fn popup_with_field(button: &egui::Response, palette: &Palette, rows: impl FnOnce(&mut Ui)) {
    opened_by(button, palette)
        .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
        .show(rows);
}

fn opened_by<'a>(button: &'a egui::Response, palette: &Palette) -> egui::Popup<'a> {
    let frame = Frame::new()
        .fill(palette.overlay)
        .stroke(egui::Stroke::new(1.0, palette.outline))
        .corner_radius(radius::CARD)
        .inner_margin(Margin::same(6));
    egui::Popup::menu(button).width(MENU_WIDTH).frame(frame)
}

/// One row; true when it was clicked.
pub fn item(ui: &mut Ui, palette: &Palette, icon: Icon, label: &str, tone: Tone) -> bool {
    let enabled = tone != Tone::Disabled;
    let color = match tone {
        Tone::Normal => palette.text,
        Tone::Danger => palette.danger,
        Tone::Disabled => palette.dim,
    };
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, response) =
        ui.allocate_exact_size(Vec2::new(ui.available_width(), MENU_ROW_HEIGHT), sense);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, label));
    if enabled && response.hovered() {
        ui.painter()
            .rect_filled(rect, f32::from(radius::CONTROL), palette.surface_hover);
    }
    let icon_rect = egui::Rect::from_center_size(
        egui::pos2(
            rect.left() + MENU_ICON_GAP + theme::size::ICON / 2.0,
            rect.center().y,
        ),
        Vec2::splat(theme::size::ICON),
    );
    icon.image(color, theme::size::ICON).paint_at(ui, icon_rect);
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), theme::body(), color);
    let pos = egui::pos2(
        icon_rect.right() + MENU_ICON_GAP,
        rect.center().y - galley.size().y / 2.0,
    );
    ui.painter().galley(pos, galley, color);
    enabled && response.clicked()
}

/// What the window menu offers, the same rows as the tray's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[expect(clippy::struct_excessive_bools, reason = "independent menu states")]
pub struct AppMenu {
    /// The engine answers: `Stop All` and `Resume All` can reach it.
    pub online: bool,
    /// Every torrent is stopped, so the row resumes instead of stopping.
    pub all_stopped: bool,
    pub alt_limits: bool,
    pub log_open: bool,
}

pub const ALT_LIMITS: &str = "Alternative Speed Limits";
pub const LOG: &str = "Log";
pub const SETTINGS: &str = "Settings…";

/// The button that opens the window menu, laid out where the caller puts it.
#[must_use]
pub fn app_menu(ui: &mut Ui, menu: AppMenu) -> Vec<Action> {
    let palette = theme::palette(ui.ctx());
    let mut actions = Vec::new();
    let button = icon_button(ui, Icon::Ellipsis, APP_MENU);
    popup(&button, &palette, |ui| {
        let tone = if menu.online {
            Tone::Normal
        } else {
            Tone::Disabled
        };
        let (icon, label, op) = if menu.all_stopped {
            (Icon::Play, "Resume All", Op::Start(Vec::new()))
        } else {
            (Icon::Square, "Stop All", Op::Stop(Vec::new()))
        };
        if item(ui, &palette, icon, label, tone) {
            actions.push(Action::Op(op));
        }
        let mark = |on: bool, off: Icon| if on { Icon::Check } else { off };
        if item(
            ui,
            &palette,
            mark(menu.alt_limits, Icon::Gauge),
            ALT_LIMITS,
            tone,
        ) {
            actions.push(Action::SetAltLimits(!menu.alt_limits));
        }
        ui.separator();
        let log = mark(menu.log_open, Icon::ScrollText);
        if item(ui, &palette, log, LOG, Tone::Normal) {
            actions.push(Action::ToggleLog);
        }
        if item(ui, &palette, Icon::Settings, SETTINGS, Tone::Normal) {
            actions.push(Action::OpenSettings);
        }
        ui.separator();
        if item(ui, &palette, Icon::EyeOff, "Hide Window", Tone::Normal) {
            actions.push(Action::HideWindow);
        }
        if item(ui, &palette, Icon::LogOut, "Quit seedfast", Tone::Normal) {
            actions.push(Action::Quit);
        }
    });
    actions
}
