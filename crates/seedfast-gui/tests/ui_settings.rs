#![allow(clippy::unwrap_used)]

mod common;

use std::sync::Arc;

use common::{Frame, harness, qbittorrent, view_model};
use egui::accesskit::Role;
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use seedfast_core::config::Config;
use seedfast_core::import::ImportReport;
use seedfast_gui::theme::ThemeChoice;
use seedfast_gui::ui::{
    self, Action, FolderPurpose, ImportView, SettingsPane, SettingsView, ThemeFiles, ViewModel,
    settings,
};

fn open(settings_view: SettingsView) -> Harness<'static, Frame> {
    open_with(Config::default(), settings_view)
}

fn open_with(config: Config, settings_view: SettingsView) -> Harness<'static, Frame> {
    let mut vm = view_model(Vec::new(), &[]);
    vm.config = Some(config);
    vm.settings = Some(settings_view);
    show(vm)
}

fn show(vm: ViewModel) -> Harness<'static, Frame> {
    let mut harness = harness(vm, |ui, vm| {
        settings::show(ui, vm, vm.settings.as_ref().unwrap())
    });
    harness.run_steps(5);
    harness
}

fn import_pane(prepare: impl FnOnce(&mut ViewModel)) -> Harness<'static, Frame> {
    let mut vm = view_model(Vec::new(), &[]);
    vm.config = Some(Config::default());
    vm.settings = Some(pane(SettingsPane::Import));
    prepare(&mut vm);
    show(vm)
}

fn pane(pane: SettingsPane) -> SettingsView {
    SettingsView {
        pane,
        ..SettingsView::default()
    }
}

#[test]
fn toggling_api_emits_save_config_with_enabled() {
    let mut harness = open(pane(SettingsPane::Api));

    harness
        .get_by_role_and_label(Role::CheckBox, "Enable API")
        .click();
    harness.run_steps(5);

    let mut expected = Config::default();
    expected.api.enabled = true;
    assert_eq!(
        harness.state().actions,
        [Action::SaveConfig(Box::new(expected))]
    );
}

#[test]
fn choosing_pane_emits_select() {
    let mut harness = open(SettingsView::default());

    harness.get_by_label("Speed").click();
    harness.run_steps(5);

    assert_eq!(
        harness.state().actions,
        [Action::SelectSettingsPane(SettingsPane::Speed)]
    );
}

#[test]
fn import_shows_report_counts() {
    let report = ImportReport {
        added: vec!["a".into(), "b".into(), "c".into()],
        skipped_known: vec!["d".into(), "e".into()],
        failed: vec![("0123456789abcdef".into(), "No torrent file".into())],
        categories_added: 10,
    };
    let harness = import_pane(|vm| vm.import = Some(ImportView::Done(Arc::new(report))));

    assert!(harness.query_by_label("3 added").is_some());
    assert!(harness.query_by_label("2 already known").is_some());
    assert!(harness.query_by_label("1 failed").is_some());
    assert!(harness.query_by_label("10 categories added").is_some());
    assert!(
        harness
            .query_by_label("01234567: No torrent file")
            .is_some()
    );
}

#[test]
fn choosing_the_backup_folder_asks_for_the_chooser() {
    let mut harness = open(pane(SettingsPane::Import));

    harness.get_by_label("Choose\u{2026}").click();
    harness.run_steps(5);

    assert_eq!(
        harness.state().actions,
        [Action::PickFolder(FolderPurpose::Import)]
    );
}

#[test]
fn the_import_pane_offers_the_qbittorrent_it_found() {
    let mut harness = import_pane(|vm| vm.import_source = Some(qbittorrent(false)));

    harness.get_by_label("6 torrents and 10 categories");
    harness.get_by_label("Import Now").click();
    harness.run_steps(5);

    assert_eq!(
        harness.state().actions,
        [Action::Import(qbittorrent(false).bt_backup.clone())]
    );
}

#[test]
fn the_import_pane_rests_while_an_import_runs() {
    let mut harness = import_pane(|vm| {
        vm.import_source = Some(qbittorrent(false));
        vm.import = Some(ImportView::Running);
    });

    harness.get_by_label("Importing\u{2026}");
    harness.get_by_label("Import Now").click();
    harness.get_by_label("Choose\u{2026}").click();
    harness.run_steps(5);

    assert_eq!(harness.state().actions, []);
}

#[test]
fn the_import_pane_warns_while_qbittorrent_looks_open() {
    let harness = import_pane(|vm| vm.import_source = Some(qbittorrent(true)));

    harness.get_by_label(
        "qBittorrent looks open. Quit it first, or both will download the same files.",
    );
}

#[test]
fn remove_password_only_when_saved() {
    let without = open(pane(SettingsPane::Api));
    assert!(without.query_by_label("Remove Password").is_none());

    let mut with = open(SettingsView {
        pane: SettingsPane::Api,
        api_password_saved: true,
    });
    with.get_by_label("Remove Password").click();
    with.run_steps(5);

    assert_eq!(
        with.state().actions,
        [Action::SetApiPassword(String::new())]
    );
}

#[test]
fn a_speed_limit_is_saved_when_entered() {
    let mut harness = open(pane(SettingsPane::Speed));

    let field = harness.get_by_role_and_label(Role::TextInput, "Download limit");
    field.click();
    field.type_text("500");
    harness.run_steps(3);
    harness.key_press(egui::Key::Enter);
    harness.run_steps(5);

    let mut expected = Config::default();
    expected.limits.down = Some(500_000);
    assert_eq!(
        harness.state().actions,
        [Action::SaveConfig(Box::new(expected))]
    );
}

#[test]
fn the_skip_patterns_save_one_per_line() {
    let mut harness = open(pane(SettingsPane::General));

    let field = harness.get_by_role_and_label(Role::MultilineTextInput, "Skip files named");
    field.click();
    field.type_text("*.scr");
    harness.run_steps(3);
    harness.key_press(egui::Key::Enter);
    harness.key_press(egui::Key::Enter);
    harness.run_steps(3);
    harness
        .get_by_role_and_label(Role::MultilineTextInput, "Skip files named")
        .type_text(" *.lnk ");
    harness.run_steps(3);
    harness.key_press(egui::Key::Tab);
    harness.run_steps(5);

    let mut expected = Config::default();
    expected.adding.skip_patterns = vec!["*.scr".into(), "*.lnk".into()];
    assert_eq!(
        harness.state().actions,
        [Action::SaveConfig(Box::new(expected))]
    );
}

#[test]
fn the_tracker_list_address_saves() {
    let mut harness = open(pane(SettingsPane::Connection));

    let field = harness.get_by_role_and_label(Role::TextInput, "Tracker list");
    field.click();
    field.type_text("https://example.org/trackers.txt");
    harness.run_steps(3);
    harness.key_press(egui::Key::Enter);
    harness.run_steps(5);

    let mut expected = Config::default();
    expected.adding.tracker_list_url = "https://example.org/trackers.txt".into();
    assert_eq!(
        harness.state().actions,
        [Action::SaveConfig(Box::new(expected))]
    );
}

#[test]
fn turning_torrent_copies_off_clears_the_folder() {
    let off = open(pane(SettingsPane::General));
    assert!(off.query_by_label("Turn Off").is_none());
    let mut config = Config::default();
    config.adding.torrent_copy_dir = "/srv/torrent-files".into();
    let mut harness = open_with(config, pane(SettingsPane::General));
    assert!(harness.query_by_label("/srv/torrent-files").is_some());

    harness.get_by_label("Turn Off").click();
    harness.run_steps(5);

    assert_eq!(
        harness.state().actions,
        [Action::SaveConfig(Box::default())]
    );
}

#[test]
fn close_emits_close() {
    let mut harness = open(SettingsView::default());

    harness.get_by_label("Close").click();
    harness.run_steps(5);

    assert_eq!(harness.state().actions, [Action::CloseSettings]);
}

#[test]
fn escape_emits_close() {
    let mut harness = open(SettingsView::default());

    harness.key_press(egui::Key::Escape);
    harness.run_steps(5);

    assert_eq!(harness.state().actions, [Action::CloseSettings]);
}

#[test]
fn settings_stay_editable_after_the_engine_failed_to_start() {
    let vm = ViewModel {
        snapshot: None,
        engine_failed: Some("The listen port is in use".to_owned()),
        config: Some(Config::default()),
        settings: Some(pane(SettingsPane::Api)),
        ..view_model(Vec::new(), &[])
    };
    let mut harness = harness(vm, ui::root);
    harness.run_steps(5);

    harness
        .get_by_role_and_label(Role::CheckBox, "Enable API")
        .click();
    harness.run_steps(5);

    let mut expected = Config::default();
    expected.api.enabled = true;
    assert_eq!(
        harness.state().actions,
        [Action::SaveConfig(Box::new(expected))]
    );
}

fn appearance(theme: ThemeChoice, files: ThemeFiles) -> ViewModel {
    ViewModel {
        config: Some(Config::default()),
        settings: Some(pane(SettingsPane::Appearance)),
        theme,
        themes: Arc::new(files),
        ..view_model(Vec::new(), &[])
    }
}

fn theme_files(names: &[&str]) -> ThemeFiles {
    ThemeFiles {
        names: names.iter().map(|name| (*name).to_owned()).collect(),
        errors: Vec::new(),
    }
}

fn choose_theme(harness: &mut Harness<'static, Frame>, label: &str) {
    harness
        .get_by_role_and_label(Role::ComboBox, "Theme")
        .click();
    harness.run_steps(5);
    harness.get_by_label(label).click();
    harness.run_steps(5);
}

#[test]
fn choosing_a_theme_asks_for_it() {
    let mut harness = show(appearance(ThemeChoice::System, theme_files(&[])));

    choose_theme(&mut harness, "Dark");

    assert_eq!(
        harness.state().actions,
        [Action::SetTheme(ThemeChoice::Dark)]
    );
}

#[test]
fn a_theme_file_is_offered_by_its_name() {
    let files = theme_files(&["noctalia.json"]);
    let mut harness = show(appearance(ThemeChoice::System, files));

    choose_theme(&mut harness, "Noctalia");

    assert_eq!(
        harness.state().actions,
        [Action::SetTheme(ThemeChoice::Named("noctalia.json".into()))]
    );
}

#[test]
fn a_theme_whose_file_is_gone_shows_system() {
    let gone = ThemeChoice::Named("noctalia.json".into());
    let harness = show(appearance(gone, theme_files(&[])));

    let combo = harness.get_by_role_and_label(Role::ComboBox, "Theme");
    assert_eq!(combo.accesskit_node().value().as_deref(), Some("System"));
}

#[test]
fn theme_files_that_fail_are_listed() {
    let files = ThemeFiles {
        names: Vec::new(),
        errors: vec![
            "broken.json: expected value at line 1 column 1".to_owned(),
            "old.json: missing field `window`".to_owned(),
        ],
    };
    let harness = show(appearance(ThemeChoice::System, files));

    harness.get_by_label("broken.json: expected value at line 1 column 1");
    harness.get_by_label("old.json: missing field `window`");
}

#[test]
fn the_theme_can_be_chosen_while_the_engine_is_down() {
    let vm = ViewModel {
        snapshot: None,
        engine_failed: Some("The listen port is in use".to_owned()),
        config: None,
        ..appearance(ThemeChoice::System, theme_files(&[]))
    };
    let mut harness = show(vm);

    choose_theme(&mut harness, "Light");

    assert_eq!(
        harness.state().actions,
        [Action::SetTheme(ThemeChoice::Light)]
    );
}
