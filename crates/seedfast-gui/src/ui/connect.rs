//! The connection screen: the engine's Web UI address and sign-in, shown
//! until a connection works.

use egui::{Align, Id, Layout, RichText, Ui};
use seedfast_core::endpoint::Endpoint;

use crate::icons::Icon;
use crate::theme::{self, space};

use super::widgets::{inline_error, primary_button, secret_field, text_field};
use super::{Action, ConnectView};

pub const TITLE: &str = "Connect to qBittorrent";
pub const ADDRESS: &str = "Address";
pub const USERNAME: &str = "Username";
pub const PASSWORD: &str = "Password";
pub const CONNECT: &str = "Connect";
const CONNECTING: &str = "Connecting…";

const FORM_WIDTH: f32 = 360.0;

/// What the user typed. It lives in egui's memory so the view model stays
/// read-only; a new endpoint from the backend fills it again.
#[derive(Debug, Clone, Default)]
struct Form {
    seeded_from: Endpoint,
    url: String,
    username: String,
    password: String,
}

impl Form {
    fn seeded(endpoint: &Endpoint) -> Self {
        Self {
            seeded_from: endpoint.clone(),
            url: endpoint.url.clone(),
            username: endpoint.username.clone(),
            password: String::new(),
        }
    }

    fn action(&self) -> Action {
        Action::Connect {
            url: self.url.trim().to_owned(),
            username: self.username.trim().to_owned(),
            password: (!self.password.is_empty()).then(|| self.password.clone()),
        }
    }
}

fn form_id() -> Id {
    Id::new("seedfast-connect-form")
}

/// The whole window while there is no working connection.
#[must_use]
pub fn show(ui: &mut Ui, view: &ConnectView) -> Vec<Action> {
    let palette = theme::palette(ui.ctx());
    let mut form = ui.data_mut(|data| {
        data.get_temp::<Form>(form_id())
            .filter(|form| form.seeded_from == view.endpoint)
            .unwrap_or_else(|| Form::seeded(&view.endpoint))
    });
    let mut submit = false;
    egui::CentralPanel::default()
        .frame(egui::Frame::new().fill(palette.window))
        .show(ui, |ui| {
            ui.with_layout(Layout::top_down(Align::Center), |ui| {
                ui.add_space((ui.available_height() * 0.5 - 200.0).max(space::XXL));
                ui.add(Icon::Plug.image(palette.accent, 48.0));
                ui.add_space(space::S);
                ui.label(
                    RichText::new(TITLE)
                        .font(theme::large_title())
                        .color(palette.text),
                );
                ui.add_space(space::XS);
                ui.label(
                    RichText::new("seedfast talks to qBittorrent through its Web UI.")
                        .font(theme::body())
                        .color(palette.secondary),
                );
                ui.add_space(space::XL);
                ui.scope(|ui| {
                    ui.set_max_width(FORM_WIDTH);
                    ui.with_layout(Layout::top_down(Align::Min), |ui| {
                        ui.spacing_mut().item_spacing.y = space::M;
                        text_field(ui, ADDRESS, &mut form.url, "http://127.0.0.1:8080");
                        text_field(ui, USERNAME, &mut form.username, "admin");
                        let password = secret_field(ui, PASSWORD, &mut form.password);
                        submit |= password.lost_focus()
                            && ui.input(|input| input.key_pressed(egui::Key::Enter));
                        if let Some(error) = &view.error {
                            inline_error(ui, error);
                        }
                    });
                });
                ui.add_space(space::L);
                let label = if view.busy { CONNECTING } else { CONNECT };
                let ready = !view.busy && !form.url.trim().is_empty();
                submit |= ui
                    .add_enabled_ui(ready, |ui| primary_button(ui, label))
                    .inner
                    .clicked();
                submit &= ready;
            });
        });
    let action = submit.then(|| form.action());
    ui.data_mut(|data| data.insert_temp(form_id(), form));
    action.into_iter().collect()
}
