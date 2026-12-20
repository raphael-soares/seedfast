#![allow(clippy::unwrap_used)]

mod common;

use std::path::PathBuf;
use std::sync::Arc;

use egui::accesskit::Role;
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use seedfast_core::engine::{AddSource, FileEntry, Inspected};
use seedfast_gui::ui::{Action, AddAction, AddView, InspectState, add_sheet};

use common::{Frame, harness, view_model};

const HASH: &str = "0123456789abcdef0123456789abcdef01234567";

fn magnet() -> String {
    format!("magnet:?xt=urn:btih:{HASH}&dn=Big+Buck+Bunny")
}

fn file(index: usize, name: &str, size: u64) -> FileEntry {
    FileEntry {
        index,
        path: PathBuf::from(name),
        size,
        done: 0,
        wanted: true,
    }
}

fn inspected(files: Vec<FileEntry>) -> InspectState {
    InspectState::Ready(Arc::new(Inspected {
        hash: HASH.into(),
        name: "Big Buck Bunny".into(),
        files,
        torrent_bytes: Vec::new(),
    }))
}

fn three_files() -> InspectState {
    inspected(vec![
        file(0, "movie.mkv", 1_000_000_000),
        file(1, "subs.srt", 40_000),
        file(2, "poster.jpg", 200_000),
    ])
}

fn sheet(add: AddView, categories: &[&str]) -> Harness<'static, Frame> {
    let mut vm = view_model(Vec::new(), categories);
    vm.add = Some(add);
    let mut harness = harness(vm, |ui, vm| {
        add_sheet::show(ui, vm, vm.add.as_ref().unwrap())
    });
    harness.run_steps(5);
    harness
}

fn with_source(inspect: InspectState) -> AddView {
    AddView {
        source: Some(AddSource::Magnet(magnet())),
        label: "Big Buck Bunny".into(),
        inspect: Some(inspect),
        ..AddView::new(String::new())
    }
}

fn click(harness: &mut Harness<'_, Frame>, label: &str) {
    harness.get_by_label(label).click();
    harness.run_steps(5);
}

fn actions(harness: &Harness<'_, Frame>) -> Vec<AddAction> {
    harness
        .state()
        .actions
        .iter()
        .filter_map(|action| match action {
            Action::Add(add) => Some(add.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn pasting_a_magnet_emits_it() {
    let mut harness = sheet(AddView::new(String::new()), &[]);

    let field = harness.get_by_role_and_label(Role::TextInput, "Magnet link");
    field.click();
    field.type_text(&magnet());
    harness.run_steps(5);
    click(&mut harness, "Add Magnet");

    assert_eq!(actions(&harness), [AddAction::Magnet(magnet())]);
}

#[test]
fn add_magnet_waits_for_text() {
    let harness = sheet(AddView::new(String::new()), &[]);

    assert!(
        harness
            .get_by_label("Add Magnet")
            .accesskit_node()
            .is_disabled()
    );
}

#[test]
fn choosing_a_file_asks_for_the_file_chooser() {
    let mut harness = sheet(AddView::new(String::new()), &[]);

    click(&mut harness, "Choose File\u{2026}");

    assert_eq!(actions(&harness), [AddAction::PickFile]);
}

#[test]
fn a_refused_link_shows_why_before_any_source() {
    let mut add = AddView::new(String::new());
    add.inspect = Some(InspectState::Failed(
        "This is not a magnet link or a torrent file.".into(),
    ));
    let harness = sheet(add, &[]);

    assert!(
        harness
            .query_by_label("This is not a magnet link or a torrent file.")
            .is_some()
    );
}

#[test]
fn add_before_metadata_sends_the_magnet() {
    let mut harness = sheet(with_source(InspectState::Fetching), &[]);

    assert!(harness.query_by_label("Fetching files\u{2026}").is_some());
    click(&mut harness, "Add");

    assert_eq!(
        actions(&harness),
        [AddAction::Confirm {
            only_files: None,
            stopped: false
        }]
    );
}

#[test]
fn every_file_starts_checked_and_adding_keeps_them_all() {
    let mut harness = sheet(with_source(three_files()), &[]);

    click(&mut harness, "Add");

    assert_eq!(
        actions(&harness),
        [AddAction::Confirm {
            only_files: Some(vec![0, 1, 2]),
            stopped: false
        }]
    );
}

fn with_a_skipped_file() -> InspectState {
    let mut skipped = file(1, "setup.scr", 40_000);
    skipped.wanted = false;
    inspected(vec![file(0, "movie.mkv", 1_000_000_000), skipped])
}

#[test]
fn skipped_files_show_unticked() {
    let harness = sheet(with_source(with_a_skipped_file()), &[]);

    let skipped = harness.get_by_label("Include setup.scr");
    assert_eq!(
        skipped.accesskit_node().toggled(),
        Some(egui::accesskit::Toggled::False)
    );
    assert!(
        harness
            .query_by_label("1 of 2 files, 1.0 GB selected")
            .is_some()
    );
}

#[test]
fn a_file_ticked_back_is_sent_as_wanted() {
    let mut harness = sheet(with_source(with_a_skipped_file()), &[]);

    click(&mut harness, "Include setup.scr");
    click(&mut harness, "Add");

    assert_eq!(
        actions(&harness),
        [AddAction::Confirm {
            only_files: Some(vec![0, 1]),
            stopped: false
        }]
    );
}

#[test]
fn an_untouched_sheet_sends_its_selection() {
    let mut harness = sheet(with_source(with_a_skipped_file()), &[]);

    click(&mut harness, "Add");

    assert_eq!(
        actions(&harness),
        [AddAction::Confirm {
            only_files: Some(vec![0]),
            stopped: false
        }]
    );
}

#[test]
fn unchecking_a_file_sends_only_files() {
    let mut harness = sheet(with_source(three_files()), &[]);

    click(&mut harness, "Include subs.srt");
    click(&mut harness, "Add");

    assert_eq!(
        actions(&harness),
        [AddAction::Confirm {
            only_files: Some(vec![0, 2]),
            stopped: false
        }]
    );
}

#[test]
fn the_selected_size_follows_the_checkboxes() {
    let mut harness = sheet(with_source(three_files()), &[]);
    assert!(
        harness
            .query_by_label("3 of 3 files, 1.0 GB selected")
            .is_some()
    );

    click(&mut harness, "Include movie.mkv");

    assert!(
        harness
            .query_by_label("2 of 3 files, 240.0 KB selected")
            .is_some()
    );
}

#[test]
fn last_file_cannot_be_unchecked_or_add_is_disabled() {
    let mut harness = sheet(with_source(inspected(vec![file(0, "only.bin", 10)])), &[]);

    click(&mut harness, "Include only.bin");

    assert!(harness.get_by_label("Add").accesskit_node().is_disabled());
    assert!(actions(&harness).is_empty());
}

#[test]
fn select_none_disables_add_and_select_all_brings_it_back() {
    let mut harness = sheet(with_source(three_files()), &[]);

    click(&mut harness, "Select None");
    assert!(harness.get_by_label("Add").accesskit_node().is_disabled());

    click(&mut harness, "Select All");
    assert!(!harness.get_by_label("Add").accesskit_node().is_disabled());
}

#[test]
fn category_choice_emits_set_category() {
    let mut harness = sheet(with_source(three_files()), &["Movies", "Music"]);

    harness
        .get_by_role_and_label(Role::ComboBox, "Category")
        .click();
    harness.run_steps(5);
    click(&mut harness, "Movies");

    assert_eq!(actions(&harness), [AddAction::SetCategory("Movies".into())]);
}

#[test]
fn start_right_away_off_adds_stopped() {
    let mut harness = sheet(with_source(three_files()), &[]);

    click(&mut harness, "Start right away");
    click(&mut harness, "Add");

    assert_eq!(
        actions(&harness),
        [AddAction::Confirm {
            only_files: Some(vec![0, 1, 2]),
            stopped: true
        }]
    );
}

#[test]
fn the_save_path_row_offers_choosing_and_resetting_a_chosen_folder() {
    let mut harness = sheet(with_source(three_files()), &[]);
    assert!(harness.query_by_label("Category folder").is_some());
    assert!(harness.query_by_label("Use category folder").is_none());
    click(&mut harness, "Choose\u{2026}");

    let mut add = with_source(three_files());
    add.save_path = Some(PathBuf::from("/mnt/torrents"));
    let mut chosen = sheet(add, &[]);
    assert!(chosen.query_by_label("/mnt/torrents").is_some());
    click(&mut chosen, "Use category folder");

    assert_eq!(actions(&harness), [AddAction::PickSavePath]);
    assert_eq!(actions(&chosen), [AddAction::ClearSavePath]);
}

#[test]
fn a_failed_inspection_shows_its_reason_and_still_allows_adding() {
    let mut harness = sheet(
        with_source(InspectState::Failed("No peers answered.".into())),
        &[],
    );

    assert!(harness.query_by_label("No peers answered.").is_some());
    click(&mut harness, "Add");

    assert_eq!(
        actions(&harness),
        [AddAction::Confirm {
            only_files: None,
            stopped: false
        }]
    );
}

#[test]
fn the_header_names_the_torrent_once_its_metadata_is_known() {
    let mut add = with_source(three_files());
    add.label = "dn from the link".into();
    let harness = sheet(add, &[]);

    assert!(harness.query_by_label("Big Buck Bunny").is_some());
}

#[test]
fn cancel_emits_cancel() {
    let mut harness = sheet(with_source(three_files()), &[]);

    click(&mut harness, "Cancel");

    assert_eq!(actions(&harness), [AddAction::Cancel]);
}

#[test]
fn escape_cancels() {
    let mut harness = sheet(AddView::new(String::new()), &[]);

    harness.key_press(egui::Key::Escape);
    harness.run_steps(3);

    assert_eq!(actions(&harness), [AddAction::Cancel]);
}
