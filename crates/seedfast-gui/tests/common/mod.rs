//! A harness for the screens: a view model in, the actions out.

#![allow(dead_code, reason = "each test file uses a part")]

use std::sync::Arc;

use egui::Ui;
use egui_kittest::Harness;
use seedfast_core::import::Source;
use seedfast_core::model::{ServerState, State, Torrent};
use seedfast_gui::gui_state::GuiState;
use seedfast_gui::snapshot::Snapshot;
use seedfast_gui::theme::{self, Palette};
use seedfast_gui::ui::{Action, ViewModel};

pub struct Frame {
    pub vm: ViewModel,
    pub actions: Vec<Action>,
}

/// A torrent with the fields the list shows set to plausible values.
pub fn torrent(hash: &str, name: &str, state: State) -> Torrent {
    Torrent {
        hash: hash.into(),
        name: name.into(),
        state,
        size: 1_500_000_000,
        progress: if state.is_complete() { 1.0 } else { 0.4 },
        has_metadata: true,
        added_on: "2026-12-01T12:00:00Z".parse().unwrap(),
        save_path: "/home/ada/Downloads".into(),
        content_path: format!("/home/ada/Downloads/{name}").into(),
        ..Torrent::default()
    }
}

/// A qBittorrent profile with six torrents and ten categories.
pub fn qbittorrent(running: bool) -> Arc<Source> {
    Arc::new(Source {
        bt_backup: "/home/ada/.local/share/qBittorrent/BT_backup".into(),
        torrents: 6,
        categories_file: Some("/home/ada/.config/qBittorrent/categories.json".into()),
        categories: 10,
        running,
    })
}

/// The view model of a running engine with these torrents and categories.
pub fn view_model(torrents: Vec<Torrent>, categories: &[&str]) -> ViewModel {
    let gui = GuiState::default();
    ViewModel {
        snapshot: Some(Arc::new(Snapshot::of(
            torrents,
            categories.iter().copied(),
            ServerState::default(),
        ))),
        sidebar_width: gui.sidebar_width,
        columns: gui.columns,
        sort: gui.sort,
        ..ViewModel::default()
    }
}

/// Installs the theme and tells whether fonts are usable: `set_fonts` takes
/// effect on the next pass, so the first one must not draw.
fn ready(ui: &Ui, palette: &Palette) -> bool {
    theme::install_with(
        ui.ctx(),
        palette,
        fastframe_text::TextRendering::platform_default(),
    );
    ui.ctx().fonts(|fonts| {
        fonts
            .families()
            .contains(&egui::FontFamily::Name("inter-semibold".into()))
    })
}

/// Draws `screen` with the view model every frame and collects its actions.
pub fn harness(
    vm: ViewModel,
    mut screen: impl FnMut(&mut Ui, &ViewModel) -> Vec<Action> + 'static,
) -> Harness<'static, Frame> {
    let palette = Palette::dark();
    let mut harness = Harness::builder()
        .with_size(egui::vec2(900.0, 600.0))
        .build_ui_state(
            move |ui, frame: &mut Frame| {
                if ready(ui, &palette) {
                    let actions = screen(ui, &frame.vm);
                    frame.actions.extend(actions);
                }
            },
            Frame {
                vm,
                actions: Vec::new(),
            },
        );
    harness.run_ok();
    harness
}
