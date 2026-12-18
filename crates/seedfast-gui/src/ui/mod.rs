//! The screens. Each draws from a read-only [`ViewModel`] and returns the
//! [`Action`]s the user took; the app applies them.

pub mod format;
pub mod menu;
pub mod widgets;

use std::sync::Arc;

use egui::{Align, Layout, Ui};

use crate::backend::Op;
use crate::icons::Icon;
use crate::snapshot::Snapshot;
use crate::theme;

use widgets::{empty_state, inline_error};

#[derive(Debug, Clone, Default)]
pub struct ViewModel {
    /// The engine's state; `None` until the first poll answers.
    pub snapshot: Option<Arc<Snapshot>>,
    /// Why the engine could not start.
    pub engine_failed: Option<String>,
    /// The last call that failed, in words.
    pub error: Option<String>,
    pub sidebar_width: f32,
}

impl ViewModel {
    #[must_use]
    pub fn menu(&self) -> menu::AppMenu {
        menu::AppMenu {
            online: self.engine_failed.is_none() && self.snapshot.is_some(),
            all_stopped: self.snapshot.as_deref().is_some_and(Snapshot::all_stopped),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    Op(Op),
    HideWindow,
    Quit,
}

/// The whole window.
#[must_use]
pub fn root(ui: &mut Ui, vm: &ViewModel) -> Vec<Action> {
    let palette = theme::palette(ui.ctx());
    let mut actions = Vec::new();
    egui::Panel::top("main-bar")
        .show_separator_line(false)
        .frame(
            egui::Frame::new()
                .fill(palette.window)
                .inner_margin(egui::Margin::symmetric(12, 10)),
        )
        .show(ui, |ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                actions.extend(menu::app_menu(ui, vm.menu()));
            });
        });
    egui::CentralPanel::default()
        .frame(egui::Frame::new().fill(palette.window))
        .show(ui, |ui| match (&vm.snapshot, &vm.engine_failed) {
            (_, Some(reason)) => {
                empty_state(
                    ui,
                    Icon::CloudOff,
                    "The torrent engine could not start",
                    Some(reason),
                    None,
                );
            }
            (None, None) => {
                empty_state(ui, Icon::Plug, "Starting…", None, None);
            }
            (Some(snapshot), None) => {
                let count = snapshot.torrents.len();
                let title = format!("{count} torrents");
                empty_state(ui, Icon::Inbox, &title, None, None);
                if let Some(error) = &vm.error {
                    ui.vertical_centered(|ui| inline_error(ui, error));
                }
            }
        });
    actions
}
