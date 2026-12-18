//! A harness for the screens: a view model in, the actions out.

use egui::Ui;
use egui_kittest::Harness;
use seedfast_gui::theme::{self, Palette};
use seedfast_gui::ui::{Action, ViewModel};

pub struct Frame {
    pub vm: ViewModel,
    pub actions: Vec<Action>,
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
