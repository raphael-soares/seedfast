mod common;

use egui::accesskit::Role;
use egui_kittest::kittest::Queryable as _;
use seedfast_core::endpoint::Endpoint;
use seedfast_gui::ui::{self, Action, ConnectView, ViewModel, connect};

fn vm(endpoint: Endpoint, error: Option<&str>) -> ViewModel {
    ViewModel {
        connect: Some(ConnectView {
            endpoint,
            error: error.map(ToOwned::to_owned),
            busy: false,
        }),
        ..ViewModel::default()
    }
}

#[test]
fn connect_emits_the_typed_profile() {
    let mut harness = common::harness(vm(Endpoint::default(), None), ui::root);
    let fields = [
        (Role::TextInput, connect::USERNAME, "media"),
        (Role::PasswordInput, connect::PASSWORD, "hunter2"),
    ];
    for (role, label, text) in fields {
        harness.get_by_role_and_label(role, label).click();
        harness.run_steps(2);
        harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
        harness.run_steps(2);
        harness.get_by_role_and_label(role, label).type_text(text);
        harness.run_steps(4);
    }

    harness.get_by_label(connect::CONNECT).click();
    harness.run_steps(4);

    assert_eq!(
        harness.state().actions,
        [Action::Connect {
            url: "http://127.0.0.1:8080".into(),
            username: "media".into(),
            password: Some("hunter2".into()),
        }]
    );
}

#[test]
fn error_shows_under_the_form() {
    let harness = common::harness(
        vm(Endpoint::default(), Some("Wrong username or password.")),
        ui::root,
    );

    assert!(
        harness
            .query_by_label("Wrong username or password.")
            .is_some()
    );
}

#[test]
fn address_defaults_to_localhost_8080() {
    let harness = common::harness(vm(Endpoint::default(), None), ui::root);

    let field = harness.get_by_role_and_label(Role::TextInput, connect::ADDRESS);
    assert_eq!(field.value().as_deref(), Some("http://127.0.0.1:8080"));
}
