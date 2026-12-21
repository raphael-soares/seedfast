#![allow(clippy::unwrap_used)]

mod common;

use std::collections::BTreeSet;
use std::sync::Arc;

use common::{Frame, harness, torrent, view_model};
use egui::accesskit::Role;
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use seedfast_core::engine::{FileEntry, Peer};
use seedfast_core::model::{State, Torrent};
use seedfast_gui::backend::Op;
use seedfast_gui::snapshot::DetailData;
use seedfast_gui::ui::detail::{downsample, show};
use seedfast_gui::ui::{Action, DetailTab, DetailView, FolderPurpose, ViewModel};

const HASH: &str = "aaaa";

fn file(index: usize, path: &str, wanted: bool) -> FileEntry {
    FileEntry {
        index,
        path: path.into(),
        size: 1_000_000,
        done: if wanted { 500_000 } else { 0 },
        wanted,
    }
}

fn detail_data(hash: &str) -> DetailData {
    DetailData {
        hash: hash.into(),
        ..DetailData::default()
    }
}

fn show_detail(
    mut vm: ViewModel,
    hash: &str,
    tab: DetailTab,
    data: Option<DetailData>,
) -> Harness<'static, Frame> {
    vm.detail = Some(DetailView {
        hash: hash.into(),
        tab,
        data: Some(Arc::new(data.unwrap_or_else(|| detail_data(hash)))),
    });
    harness(vm, |ui, vm| show(ui, vm, vm.detail.as_ref().unwrap()))
}

fn open(tab: DetailTab, data: Option<DetailData>, state: State) -> Harness<'static, Frame> {
    let vm = view_model(vec![torrent(HASH, "Ubuntu", state)], &[]);
    show_detail(vm, HASH, tab, data)
}

fn with_files(files: Vec<FileEntry>) -> Harness<'static, Frame> {
    let data = DetailData {
        files,
        ..detail_data(HASH)
    };
    open(DetailTab::Files, Some(data), State::Downloading)
}

fn click(harness: &mut Harness<'static, Frame>, label: &str) {
    harness.get_by_label(label).click();
    harness.run();
}

#[test]
fn skipping_a_file_sends_only_files() {
    let mut harness = with_files(vec![
        file(0, "a.mkv", true),
        file(1, "b.mkv", true),
        file(2, "c.mkv", true),
    ]);

    click(&mut harness, "Download b.mkv");

    assert_eq!(
        harness.state().actions,
        [Action::Op(Op::SetOnlyFiles {
            hash: HASH.into(),
            files: vec![0, 2],
        })]
    );
}

#[test]
fn wanting_a_skipped_file_adds_it_to_the_download() {
    let mut harness = with_files(vec![file(0, "a.mkv", true), file(1, "b.mkv", false)]);

    click(&mut harness, "Download b.mkv");

    assert_eq!(
        harness.state().actions,
        [Action::Op(Op::SetOnlyFiles {
            hash: HASH.into(),
            files: vec![0, 1],
        })]
    );
}

#[test]
fn last_wanted_file_cannot_be_skipped() {
    let mut harness = with_files(vec![file(0, "a.mkv", true), file(1, "b.mkv", false)]);

    click(&mut harness, "Download a.mkv");

    assert!(harness.state().actions.is_empty());
}

fn two_seasons(skipped: &[usize]) -> Vec<FileEntry> {
    [
        "Show/Season 1/e1.mkv",
        "Show/Season 1/e2.mkv",
        "Show/Season 2/e1.mkv",
    ]
    .iter()
    .enumerate()
    .map(|(index, path)| file(index, path, !skipped.contains(&index)))
    .collect()
}

fn keeps(files: &[usize]) -> Action {
    Action::Op(Op::SetOnlyFiles {
        hash: HASH.into(),
        files: files.to_vec(),
    })
}

#[test]
fn only_the_top_folder_starts_open() {
    let harness = with_files(two_seasons(&[]));

    assert!(harness.query_by_label("Download Show/Season 1").is_some());
    assert!(harness.query_by_label("Download Show/Season 2").is_some());
    assert!(
        harness
            .query_by_label("Download Show/Season 1/e1.mkv")
            .is_none()
    );
}

#[test]
fn opening_a_folder_shows_its_files_and_closing_it_hides_them() {
    let mut harness = with_files(two_seasons(&[]));

    click(&mut harness, "Expand Show/Season 1");

    assert!(
        harness
            .query_by_label("Download Show/Season 1/e2.mkv")
            .is_some()
    );
    assert!(
        harness
            .query_by_label("Download Show/Season 2/e1.mkv")
            .is_none()
    );

    click(&mut harness, "Collapse Show/Season 1");

    assert!(
        harness
            .query_by_label("Download Show/Season 1/e2.mkv")
            .is_none()
    );
}

#[test]
fn a_folder_box_skips_every_file_inside_it() {
    let mut harness = with_files(two_seasons(&[]));

    click(&mut harness, "Download Show/Season 1");

    assert_eq!(harness.state().actions, [keeps(&[2])]);
}

#[test]
fn a_folder_with_some_files_skipped_is_mixed_and_one_click_wants_them_all() {
    let mut harness = with_files(two_seasons(&[1]));
    let toggled = |harness: &Harness<'static, Frame>, label: &str| {
        harness.get_by_label(label).accesskit_node().toggled()
    };

    assert_eq!(
        toggled(&harness, "Download Show/Season 1"),
        Some(egui::accesskit::Toggled::Mixed)
    );
    assert_eq!(
        toggled(&harness, "Download Show/Season 2"),
        Some(egui::accesskit::Toggled::True)
    );

    click(&mut harness, "Download Show/Season 1");

    assert_eq!(harness.state().actions, [keeps(&[0, 1, 2])]);
}

#[test]
fn a_folder_holding_every_wanted_file_cannot_be_skipped() {
    let mut harness = with_files(two_seasons(&[2]));

    click(&mut harness, "Download Show/Season 1");

    assert!(harness.state().actions.is_empty());
}

#[test]
fn the_box_for_the_whole_torrent_cannot_be_unticked() {
    let mut harness = with_files(two_seasons(&[]));

    click(&mut harness, "Download Show");

    assert!(harness.state().actions.is_empty());
}

#[test]
fn files_at_the_top_hang_from_a_row_named_after_the_torrent() {
    let mut harness = with_files(vec![file(0, "a.mkv", true), file(1, "b.mkv", false)]);

    click(&mut harness, "Download Ubuntu");

    assert_eq!(harness.state().actions, [keeps(&[0, 1])]);
}

#[test]
fn a_torrent_with_thousands_of_files_draws_only_the_rows_in_view() {
    let files = (0..5_000)
        .map(|index| file(index, &format!("Pack/{index:04}.flac"), true))
        .collect();

    let harness = with_files(files);

    let drawn = harness
        .query_all_by_label_contains("Download Pack/")
        .count();
    assert!((1..100).contains(&drawn), "{drawn} rows drawn");
}

#[test]
fn close_returns_to_the_list() {
    let mut harness = open(DetailTab::General, None, State::Downloading);

    click(&mut harness, "Close");

    assert_eq!(harness.state().actions, [Action::CloseDetail]);
}

#[test]
fn escape_returns_to_the_list() {
    let mut harness = open(DetailTab::General, None, State::Downloading);

    harness.key_press(egui::Key::Escape);
    harness.run();

    assert_eq!(harness.state().actions, [Action::CloseDetail]);
}

#[test]
fn escape_is_left_to_the_delete_question_above() {
    let mut vm = view_model(vec![torrent(HASH, "Ubuntu", State::Downloading)], &[]);
    vm.deleting = Some(vec![HASH.into()]);
    let mut harness = show_detail(vm, HASH, DetailTab::General, None);

    harness.key_press(egui::Key::Escape);
    harness.run();

    assert!(harness.state().actions.is_empty());
}

#[test]
fn tabs_switch() {
    let mut harness = open(DetailTab::General, None, State::Downloading);

    click(&mut harness, "Peers");

    assert_eq!(
        harness.state().actions,
        [Action::SelectDetailTab(DetailTab::Peers)]
    );
}

#[test]
fn the_options_tab_is_reachable() {
    let mut harness = open(DetailTab::General, None, State::Downloading);

    click(&mut harness, "Options");

    assert_eq!(
        harness.state().actions,
        [Action::SelectDetailTab(DetailTab::Options)]
    );
}

#[test]
fn missing_torrent_says_so_and_can_be_closed() {
    let vm = view_model(Vec::new(), &[]);
    let mut harness = show_detail(vm, HASH, DetailTab::General, None);

    harness.get_by_label("This torrent is no longer in the list");
    click(&mut harness, "Close");

    assert_eq!(harness.state().actions, [Action::CloseDetail]);
}

#[test]
fn a_running_torrent_can_be_stopped() {
    let mut harness = open(DetailTab::General, None, State::Downloading);

    click(&mut harness, "Stop");

    assert_eq!(
        harness.state().actions,
        [Action::Op(Op::Stop(vec![HASH.into()]))]
    );
}

#[test]
fn a_stopped_torrent_can_be_started() {
    let mut harness = open(DetailTab::General, None, State::StoppedDl);

    click(&mut harness, "Start");

    assert_eq!(
        harness.state().actions,
        [Action::Op(Op::Start(vec![HASH.into()]))]
    );
}

#[test]
fn remove_asks_about_this_torrent() {
    let mut harness = open(DetailTab::General, None, State::Downloading);

    click(&mut harness, "Remove");

    assert_eq!(
        harness.state().actions,
        [Action::AskDelete(vec![HASH.into()])]
    );
}

#[test]
fn open_folder_opens_the_save_path() {
    let mut harness = open(
        DetailTab::General,
        Some(detail_data(HASH)),
        State::Downloading,
    );

    click(&mut harness, "Open Folder");

    assert_eq!(
        harness.state().actions,
        [Action::OpenFolder("/home/ada/Downloads".into())]
    );
}

#[test]
fn a_download_in_progress_shows_time_left_and_the_bar() {
    let harness = open(
        DetailTab::General,
        Some(detail_data(HASH)),
        State::Downloading,
    );

    harness.get_by_label("Time left");
    harness.get_by_label("Pieces on disk");
    harness.get_by_label("Download progress");
}

#[test]
fn a_finished_torrent_shows_seeding_time_and_no_bars() {
    let harness = open(
        DetailTab::General,
        Some(detail_data(HASH)),
        State::Uploading,
    );

    harness.get_by_label("Seeding for");
    assert!(harness.query_by_label("Pieces on disk").is_none());
    assert!(harness.query_by_label("Download progress").is_none());
}

#[test]
fn show_more_reveals_the_info_hash_and_show_less_hides_it() {
    let mut harness = open(DetailTab::General, None, State::Downloading);
    assert!(harness.query_by_label("Info hash").is_none());

    click(&mut harness, "Show more");
    harness.get_by_label("Info hash");
    click(&mut harness, "Show less");

    assert!(harness.query_by_label("Info hash").is_none());
}

#[test]
fn no_peers_says_so() {
    let harness = open(
        DetailTab::Peers,
        Some(detail_data(HASH)),
        State::Downloading,
    );

    harness.get_by_label("No peers connected");
}

#[test]
fn peers_list_their_address_and_client() {
    let data = DetailData {
        peers: vec![Peer {
            address: "203.0.113.7:6881".into(),
            client: Some("qBittorrent 5.0".into()),
            downloaded: 2_000_000,
            uploaded: 0,
        }],
        ..detail_data(HASH)
    };

    let harness = open(DetailTab::Peers, Some(data), State::Downloading);

    harness.get_by_label("203.0.113.7:6881");
    harness.get_by_label("qBittorrent 5.0");
}

#[test]
fn trackers_list_their_urls() {
    let data = DetailData {
        trackers: vec!["udp://tracker.example.org:1337/announce".into()],
        ..detail_data(HASH)
    };

    let harness = open(DetailTab::Trackers, Some(data), State::Downloading);

    harness.get_by_label("udp://tracker.example.org:1337/announce");
}

#[test]
fn move_data_asks_for_a_folder_for_this_torrent() {
    let mut harness = open(DetailTab::Options, None, State::Downloading);

    click(&mut harness, "Move Data…");

    assert_eq!(
        harness.state().actions,
        [Action::PickFolder(FolderPurpose::Move(vec![HASH.into()]))]
    );
}

fn with_tags(own: &[&str], elsewhere: &[&str]) -> Harness<'static, Frame> {
    let tagged = |hash: &str, tags: &[&str]| Torrent {
        tags: tags.iter().map(|tag| (*tag).to_owned()).collect(),
        ..torrent(hash, "Ubuntu", State::Downloading)
    };
    let vm = view_model(vec![tagged(HASH, own), tagged("bbbb", elsewhere)], &[]);
    show_detail(vm, HASH, DetailTab::Options, None)
}

fn tag_set(tag: &str) -> BTreeSet<String> {
    BTreeSet::from([tag.to_owned()])
}

#[test]
fn the_x_on_a_tag_takes_it_off_this_torrent() {
    let mut harness = with_tags(&["library", "stalled"], &[]);

    click(&mut harness, "Remove stalled");

    assert_eq!(
        harness.state().actions,
        [Action::Op(Op::RemoveTags {
            hashes: vec![HASH.into()],
            tags: tag_set("stalled"),
        })]
    );
}

#[test]
fn the_plus_offers_the_tags_in_use_that_this_torrent_lacks() {
    let mut harness = with_tags(&["library"], &["library", "stalled"]);

    click(&mut harness, "Add Tag");

    assert!(harness.query_by_label("Add library").is_none());

    click(&mut harness, "Add stalled");

    assert_eq!(
        harness.state().actions,
        [Action::Op(Op::AddTags {
            hashes: vec![HASH.into()],
            tags: tag_set("stalled"),
        })]
    );
}

#[test]
fn a_new_tag_is_typed_and_added_with_enter() {
    let mut harness = with_tags(&[], &[]);

    click(&mut harness, "Add Tag");
    let field = harness.get_by_role_and_label(Role::TextInput, "New tag");
    field.click();
    field.type_text("to watch");
    harness.run_steps(5);
    harness.key_press(egui::Key::Enter);
    harness.run();

    assert_eq!(
        harness.state().actions,
        [Action::Op(Op::AddTags {
            hashes: vec![HASH.into()],
            tags: tag_set("to watch"),
        })]
    );
}

#[test]
fn choosing_a_category_sets_it_on_this_torrent() {
    let vm = view_model(
        vec![torrent(HASH, "Ubuntu", State::Downloading)],
        &["Movies", "Music"],
    );
    let mut harness = show_detail(vm, HASH, DetailTab::Options, None);

    harness
        .get_by_role_and_label(Role::ComboBox, "Category")
        .click();
    harness.run_steps(5);
    click(&mut harness, "Movies");

    assert_eq!(
        harness.state().actions,
        [Action::Op(Op::SetCategory {
            hashes: vec![HASH.into()],
            category: "Movies".into(),
        })]
    );
}

#[test]
fn choosing_uncategorized_clears_the_category() {
    let mut categorized = torrent(HASH, "Ubuntu", State::Downloading);
    categorized.category = "Movies".into();
    let vm = view_model(vec![categorized], &["Movies"]);
    let mut harness = show_detail(vm, HASH, DetailTab::Options, None);

    harness
        .get_by_role_and_label(Role::ComboBox, "Category")
        .click();
    harness.run_steps(5);
    click(&mut harness, "Uncategorized");

    assert_eq!(
        harness.state().actions,
        [Action::Op(Op::SetCategory {
            hashes: vec![HASH.into()],
            category: String::new(),
        })]
    );
}

fn three_torrents() -> (ViewModel, Vec<String>) {
    let vm = view_model(
        vec![
            torrent("aaaa", "Alpine", State::Downloading),
            torrent("bbbb", "Debian", State::Downloading),
            torrent("cccc", "Ubuntu", State::Downloading),
        ],
        &[],
    );
    let order = vm.visible().iter().map(|t| t.hash.clone()).collect();
    (vm, order)
}

#[test]
fn arrow_down_shows_the_next_torrent() {
    let (vm, order) = three_torrents();
    let mut harness = show_detail(vm, &order[0], DetailTab::General, None);

    harness.key_press(egui::Key::ArrowDown);
    harness.run();

    assert_eq!(
        harness.state().actions,
        [Action::ShowDetail(order[1].clone())]
    );
}

#[test]
fn arrow_up_shows_the_previous_torrent() {
    let (vm, order) = three_torrents();
    let mut harness = show_detail(vm, &order[1], DetailTab::General, None);

    harness.key_press(egui::Key::ArrowUp);
    harness.run();

    assert_eq!(
        harness.state().actions,
        [Action::ShowDetail(order[0].clone())]
    );
}

#[test]
fn arrow_up_on_the_first_torrent_stays_put() {
    let (vm, order) = three_torrents();
    let mut harness = show_detail(vm, &order[0], DetailTab::General, None);

    harness.key_press(egui::Key::ArrowUp);
    harness.run();

    assert!(harness.state().actions.is_empty());
}

#[test]
fn pieces_bar_downsamples() {
    let pieces = [
        true, true, true, false, false, false, true, false, false, false,
    ];

    assert_eq!(downsample(&pieces, 5), [1.0, 0.5, 0.0, 0.5, 0.0]);
}

#[test]
fn pieces_bar_stretches_few_pieces_over_many_pixels() {
    assert_eq!(downsample(&[true, false], 4), [1.0, 1.0, 0.0, 0.0]);
}

#[test]
fn pieces_bar_has_no_columns_without_pieces() {
    assert!(downsample(&[], 10).is_empty());
}
