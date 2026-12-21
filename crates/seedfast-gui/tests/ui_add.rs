#![allow(clippy::unwrap_used)]

mod common;

use std::path::PathBuf;
use std::sync::Arc;

use egui::accesskit::Role;
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use seedfast_core::engine::{AddSource, FileEntry, Inspected};
use seedfast_core::model::{ServerState, State, Torrent};
use seedfast_gui::snapshot::Snapshot;
use seedfast_gui::ui::{Action, AddAction, AddView, InspectState, ViewModel, add_sheet};

use common::{Frame, harness, torrent, view_model};

const HASH: &str = "0123456789abcdef0123456789abcdef01234567";
const LINK_FIELD: &str = "Magnet link";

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

fn draw(ui: &mut egui::Ui, vm: &ViewModel) -> Vec<Action> {
    match &vm.add {
        Some(add) => add_sheet::show(ui, vm, add),
        None => Vec::new(),
    }
}

fn sheet_in(mut vm: ViewModel, add: AddView) -> Harness<'static, Frame> {
    vm.add = Some(add);
    let mut harness = harness(vm, draw);
    harness.run_steps(5);
    harness
}

fn sheet(add: AddView, categories: &[&str]) -> Harness<'static, Frame> {
    sheet_in(view_model(Vec::new(), categories), add)
}

/// The sheet opens empty and the clipboard answers on the next frame, as
/// the window does after `RequestPaste`.
fn opened_with_clipboard(clipboard: &str) -> Harness<'static, Frame> {
    let mut harness = harness(view_model(Vec::new(), &[]), draw);
    harness.state_mut().vm.add = Some(AddView::new(String::new()));
    harness.step();
    harness.event(egui::Event::Paste(clipboard.to_owned()));
    harness.run_steps(5);
    harness
}

fn with_source(inspect: InspectState) -> AddView {
    AddView {
        source: Some(AddSource::Magnet(magnet())),
        hash: HASH.into(),
        label: "Big Buck Bunny".into(),
        inspect: Some(inspect),
        ..AddView::new(String::new())
    }
}

fn click(harness: &mut Harness<'_, Frame>, label: &str) {
    harness.get_by_label(label).click();
    harness.run_steps(5);
}

fn type_in(harness: &mut Harness<'_, Frame>, field: &str, text: &str) {
    let field = harness.get_by_role_and_label(Role::TextInput, field);
    field.click();
    field.type_text(text);
    harness.run_steps(5);
}

fn link(harness: &Harness<'_, Frame>) -> String {
    harness
        .get_by_role_and_label(Role::TextInput, LINK_FIELD)
        .accesskit_node()
        .value()
        .unwrap_or_default()
}

fn add_is_off(harness: &Harness<'_, Frame>) -> bool {
    harness.get_by_label("Add").accesskit_node().is_disabled()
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

fn confirm(only_files: Option<&[usize]>, stopped: bool) -> AddAction {
    AddAction::Confirm {
        only_files: only_files.map(<[usize]>::to_vec),
        stopped,
    }
}

#[test]
fn a_magnet_pasted_in_the_field_is_taken_without_a_button() {
    let mut harness = sheet(AddView::new(String::new()), &[]);

    harness
        .get_by_role_and_label(Role::TextInput, LINK_FIELD)
        .click();
    harness.run_steps(2);
    harness.event(egui::Event::Paste(magnet()));
    harness.run_steps(5);

    assert_eq!(actions(&harness), [AddAction::Magnet(magnet())]);
}

#[test]
fn a_magnet_on_the_clipboard_fills_the_field_when_the_sheet_opens() {
    let harness = opened_with_clipboard(&format!("  {}\n", magnet()));

    assert_eq!(link(&harness), magnet());
    assert_eq!(actions(&harness), [AddAction::Magnet(magnet())]);
}

#[test]
fn other_text_on_the_clipboard_leaves_the_field_empty() {
    let harness = opened_with_clipboard("groceries: milk, eggs");

    assert_eq!(link(&harness), "");
    assert!(actions(&harness).is_empty());
}

#[test]
fn before_a_source_the_sheet_says_what_to_do_and_add_is_off() {
    let harness = sheet(AddView::new(String::new()), &[]);

    assert!(
        harness
            .query_by_label("Paste a magnet link or choose a .torrent file.")
            .is_some()
    );
    assert!(add_is_off(&harness));
}

#[test]
fn enter_on_text_that_is_no_magnet_sends_it_to_be_refused() {
    let mut harness = sheet(AddView::new(String::new()), &[]);

    type_in(&mut harness, LINK_FIELD, "hello");
    harness.key_press(egui::Key::Enter);
    harness.run_steps(5);

    assert_eq!(actions(&harness), [AddAction::Magnet("hello".into())]);
}

#[test]
fn enter_in_the_link_field_does_not_add_the_torrent() {
    let mut harness = sheet(with_source(three_files()), &[]);

    type_in(&mut harness, LINK_FIELD, " and more");
    harness.key_press(egui::Key::Enter);
    harness.run_steps(5);

    assert!(actions(&harness).is_empty());
    assert_eq!(link(&harness), magnet());
}

#[test]
fn another_magnet_in_the_field_replaces_the_source() {
    let other = "magnet:?xt=urn:btih:ffffffffffffffffffffffffffffffffffffffff";
    let mut harness = sheet(with_source(three_files()), &[]);

    harness
        .get_by_role_and_label(Role::TextInput, LINK_FIELD)
        .click();
    harness.run_steps(2);
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    harness.event(egui::Event::Paste(other.to_owned()));
    harness.run_steps(5);

    assert_eq!(actions(&harness), [AddAction::Magnet(other.into())]);
}

#[test]
fn a_chosen_file_shows_its_name_in_the_field() {
    let add = AddView {
        source: Some(AddSource::Bytes(Vec::new())),
        hash: HASH.into(),
        label: "big-buck-bunny.torrent".into(),
        inspect: Some(three_files()),
        ..AddView::new(String::new())
    };

    let harness = sheet(add, &[]);

    assert_eq!(link(&harness), "big-buck-bunny.torrent");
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

    assert!(
        harness
            .query_by_label("Fetching the file list\u{2026}")
            .is_some()
    );
    assert!(
        harness
            .query_by_label("You can add it now: every file downloads.")
            .is_some()
    );
    click(&mut harness, "Add");

    assert_eq!(actions(&harness), [confirm(None, false)]);
}

#[test]
fn every_file_starts_checked_and_adding_keeps_them_all() {
    let mut harness = sheet(with_source(three_files()), &[]);

    click(&mut harness, "Add");

    assert_eq!(actions(&harness), [confirm(Some(&[0, 1, 2]), false)]);
}

fn with_a_skipped_file() -> InspectState {
    let mut skipped = file(1, "setup.scr", 40_000);
    skipped.wanted = false;
    inspected(vec![file(0, "movie.mkv", 1_000_000_000), skipped])
}

#[test]
fn skipped_files_show_unticked() {
    let harness = sheet(with_source(with_a_skipped_file()), &[]);

    let skipped = harness.get_by_label("Download setup.scr");
    assert_eq!(
        skipped.accesskit_node().toggled(),
        Some(egui::accesskit::Toggled::False)
    );
    assert!(harness.query_by_label("1 of 2 files, 1.0 GB").is_some());
}

#[test]
fn a_file_ticked_back_is_sent_as_wanted() {
    let mut harness = sheet(with_source(with_a_skipped_file()), &[]);

    click(&mut harness, "Download setup.scr");
    click(&mut harness, "Add");

    assert_eq!(actions(&harness), [confirm(Some(&[0, 1]), false)]);
}

#[test]
fn an_untouched_sheet_sends_its_selection() {
    let mut harness = sheet(with_source(with_a_skipped_file()), &[]);

    click(&mut harness, "Add");

    assert_eq!(actions(&harness), [confirm(Some(&[0]), false)]);
}

#[test]
fn unchecking_a_file_sends_only_files() {
    let mut harness = sheet(with_source(three_files()), &[]);

    click(&mut harness, "Download subs.srt");
    click(&mut harness, "Add");

    assert_eq!(actions(&harness), [confirm(Some(&[0, 2]), false)]);
}

#[test]
fn the_count_and_the_room_needed_follow_the_boxes() {
    let mut add = with_source(three_files());
    add.free = Some(412_960_000_000);
    let mut harness = sheet(add, &[]);
    assert!(harness.query_by_label("412 GB free").is_some());
    assert!(harness.query_by_label("3 of 3 files, 1.0 GB").is_some());
    assert!(harness.query_by_label("1.0 GB needed").is_some());

    click(&mut harness, "Download movie.mkv");

    assert!(harness.query_by_label("2 of 3 files, 240.0 KB").is_some());
    assert!(harness.query_by_label("240.0 KB needed").is_some());
}

#[test]
fn nothing_is_needed_before_the_files_are_known() {
    let mut add = with_source(InspectState::Fetching);
    add.free = Some(412_960_000_000);
    let harness = sheet(add, &[]);

    assert!(harness.query_by_label("412 GB free").is_some());
    assert!(harness.query_by_label_contains("needed").is_none());
}

#[test]
fn unticking_the_only_file_turns_add_off() {
    let mut harness = sheet(with_source(inspected(vec![file(0, "only.bin", 10)])), &[]);

    click(&mut harness, "Download only.bin");

    assert!(add_is_off(&harness));
    assert!(harness.query_by_label("Keep at least one file.").is_some());
}

#[test]
fn the_box_of_the_torrent_sets_every_file() {
    let mut harness = sheet(with_source(three_files()), &[]);

    click(&mut harness, "Download Big Buck Bunny");
    assert!(add_is_off(&harness));

    click(&mut harness, "Download Big Buck Bunny");
    click(&mut harness, "Add");

    assert_eq!(actions(&harness), [confirm(Some(&[0, 1, 2]), false)]);
}

#[test]
fn the_ticks_start_over_for_another_torrent() {
    let mut harness = sheet(with_source(three_files()), &[]);
    click(&mut harness, "Download subs.srt");

    let other = "f".repeat(40);
    harness.state_mut().vm.add = Some(AddView {
        hash: other.clone(),
        inspect: Some(InspectState::Ready(Arc::new(Inspected {
            hash: other,
            name: "Sintel".into(),
            files: vec![file(0, "sintel.mkv", 700), file(1, "sintel.srt", 7)],
            torrent_bytes: Vec::new(),
        }))),
        ..with_source(InspectState::Fetching)
    });
    harness.run_steps(5);
    click(&mut harness, "Add");

    assert_eq!(actions(&harness), [confirm(Some(&[0, 1]), false)]);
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

    assert_eq!(actions(&harness), [confirm(Some(&[0, 1, 2]), true)]);
}

fn with_folders(categories: &[&str]) -> ViewModel {
    let mut snapshot = Snapshot::of(
        Vec::new(),
        categories.iter().copied(),
        ServerState::default(),
    );
    snapshot.default_dir = "/home/ada/Downloads".into();
    snapshot.category_folders = vec![
        ("Shows".into(), Some("/home/ada/Videos/Shows".into())),
        ("Shows/Anime".into(), None),
        ("Games".into(), Some("/mnt/games".into())),
    ];
    ViewModel {
        snapshot: Some(Arc::new(snapshot)),
        home: "/home/ada".into(),
        ..view_model(Vec::new(), categories)
    }
}

fn in_category(category: &str) -> Harness<'static, Frame> {
    let categories = ["Shows", "Shows/Anime", "Games", "Books"];
    let add = AddView {
        category: category.into(),
        ..with_source(three_files())
    };
    sheet_in(with_folders(&categories), add)
}

#[test]
fn save_to_shows_where_the_category_puts_the_torrent() {
    assert!(
        in_category("Shows")
            .query_by_label("~/Videos/Shows")
            .is_some()
    );
    assert!(in_category("Games").query_by_label("/mnt/games").is_some());
}

#[test]
fn a_category_without_a_folder_uses_its_parents_and_then_the_default() {
    assert!(
        in_category("Shows/Anime")
            .query_by_label("~/Videos/Shows")
            .is_some()
    );
    assert!(in_category("Books").query_by_label("~/Downloads").is_some());
    assert!(in_category("").query_by_label("~/Downloads").is_some());
}

#[test]
fn a_chosen_folder_wins_and_can_be_given_back() {
    let mut plain = in_category("Shows");
    assert!(plain.query_by_label("Use category folder").is_none());
    click(&mut plain, "Choose\u{2026}");

    let mut add = with_source(three_files());
    add.category = "Shows".into();
    add.save_path = Some(PathBuf::from("/mnt/torrents"));
    let mut chosen = sheet_in(with_folders(&["Shows"]), add);
    assert!(chosen.query_by_label("/mnt/torrents").is_some());
    click(&mut chosen, "Use category folder");

    assert_eq!(actions(&plain), [AddAction::PickSavePath]);
    assert_eq!(actions(&chosen), [AddAction::ClearSavePath]);
}

fn tagged(own: &[&str], in_use: &[&str]) -> Harness<'static, Frame> {
    let elsewhere = Torrent {
        tags: in_use.iter().map(|tag| (*tag).to_owned()).collect(),
        ..torrent("bbbb", "Ubuntu", State::Uploading)
    };
    let add = AddView {
        tags: own.iter().map(|tag| (*tag).to_owned()).collect(),
        ..with_source(three_files())
    };
    sheet_in(view_model(vec![elsewhere], &[]), add)
}

#[test]
fn the_x_on_a_tag_takes_it_off() {
    let mut harness = tagged(&["library", "stalled"], &[]);

    click(&mut harness, "Remove stalled");

    assert_eq!(actions(&harness), [AddAction::RemoveTag("stalled".into())]);
}

#[test]
fn the_plus_offers_the_tags_in_use() {
    let mut harness = tagged(&["library"], &["library", "stalled"]);

    click(&mut harness, "Add Tag");
    assert!(harness.query_by_label("Add library").is_none());
    click(&mut harness, "Add stalled");

    assert_eq!(actions(&harness), [AddAction::AddTag("stalled".into())]);
}

#[test]
fn a_new_tag_confirmed_with_enter_does_not_add_the_torrent() {
    let mut harness = tagged(&[], &[]);

    click(&mut harness, "Add Tag");
    type_in(&mut harness, "New tag", "to watch");
    harness.key_press(egui::Key::Enter);
    harness.run_steps(5);

    assert_eq!(actions(&harness), [AddAction::AddTag("to watch".into())]);
}

#[test]
fn a_failed_inspection_shows_its_reason_and_still_allows_adding() {
    let mut harness = sheet(
        with_source(InspectState::Failed("No peers answered.".into())),
        &[],
    );

    assert!(harness.query_by_label("No peers answered.").is_some());
    click(&mut harness, "Add");

    assert_eq!(actions(&harness), [confirm(None, false)]);
}

#[test]
fn the_header_names_the_torrent_once_its_metadata_is_known() {
    let in_a_folder = vec![file(0, "bbb/movie.mkv", 10), file(1, "bbb/subs.srt", 1)];
    let mut add = with_source(inspected(in_a_folder));
    add.label = "dn from the link".into();
    let harness = sheet(add, &[]);

    assert!(harness.query_by_label("Big Buck Bunny").is_some());
    assert!(harness.query_by_label("dn from the link").is_none());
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
