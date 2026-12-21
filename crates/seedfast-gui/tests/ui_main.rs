#![allow(clippy::unwrap_used, clippy::panic)]

mod common;

use std::collections::BTreeSet;

use common::{Frame, harness, qbittorrent, torrent, view_model};
use egui::Modifiers;
use egui::accesskit::Role;
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use seedfast_core::model::{Filter, State, StateFilter, Torrent};
use seedfast_gui::backend::Op;
use seedfast_gui::gui_state::{Column, Sort};
use seedfast_gui::ui::{self, Action, ImportView, ViewModel};

fn with_category(hash: &str, name: &str, category: &str) -> Torrent {
    Torrent {
        category: category.into(),
        ..torrent(hash, name, State::Downloading)
    }
}

fn library() -> ViewModel {
    view_model(
        vec![
            with_category("aa", "Dune", "Books"),
            with_category("bb", "Berserk", "Books/Mangas"),
            with_category("cc", "Alien", ""),
        ],
        &["Books", "Books/Mangas"],
    )
}

fn sidebar(vm: ViewModel) -> Harness<'static, Frame> {
    harness(vm, ui::sidebar::show)
}

fn list(vm: ViewModel) -> Harness<'static, Frame> {
    harness(vm, ui::list::show)
}

fn toolbar(vm: ViewModel) -> Harness<'static, Frame> {
    harness(vm, ui::toolbar::show)
}

fn three_rows() -> ViewModel {
    view_model(
        vec![
            torrent("aa", "Alpha", State::Downloading),
            torrent("bb", "Bravo", State::Downloading),
            torrent("cc", "Charlie", State::StoppedDl),
        ],
        &[],
    )
}

fn set(hashes: &[&str]) -> BTreeSet<String> {
    hashes.iter().map(|h| (*h).to_owned()).collect()
}

fn hashes(list: &[&str]) -> Vec<String> {
    list.iter().map(|h| (*h).to_owned()).collect()
}

fn window(vm: ViewModel) -> Harness<'static, Frame> {
    harness(vm, ui::root)
}

fn tagged(hash: &str, name: &str, tag: &str) -> Torrent {
    Torrent {
        tags: vec![tag.into()],
        ..torrent(hash, name, State::Downloading)
    }
}

#[test]
fn the_sidebar_has_no_tracker_section_and_no_foot() {
    let mut seeded = torrent("aa", "Dune", State::Downloading);
    seeded.trackers = vec!["t.example".into()];
    let mut harness = sidebar(view_model(vec![seeded], &[]));

    harness.run();

    assert!(harness.query_by_label("Trackers").is_none());
    assert!(harness.query_by_label("t.example").is_none());
    assert!(harness.query_by_label_contains("B/s").is_none());
}

#[test]
fn a_tag_with_no_torrent_shows_in_the_sidebar() {
    let mut vm = view_model(Vec::new(), &[]);
    let snapshot = std::sync::Arc::make_mut(vm.snapshot.as_mut().unwrap());
    snapshot.tags = vec!["library".into()];
    let mut harness = sidebar(vm);
    harness.run();

    harness.get_by_label("Tags").click();
    harness.run();

    harness.get_by_label("library");
}

#[test]
fn a_category_shows_its_children_once_it_is_clicked() {
    let mut harness = sidebar(library());
    harness.run();

    harness.get_by_label("All Torrents, 3");
    assert!(harness.query_by_label("Mangas").is_none());
    harness.get_by_label("Books").click();
    harness.run();

    harness.get_by_label("Mangas");
    assert_eq!(
        harness.state().actions,
        [Action::SelectFilter(Filter::Category("Books".into()))]
    );
}

#[test]
fn clicking_the_chosen_category_again_hides_its_children() {
    let mut vm = library();
    vm.filter = Filter::Category("Books".into());
    let mut harness = sidebar(vm);
    harness.run();

    harness.get_by_label("Books").click();
    harness.run();
    harness.get_by_label("Mangas");

    harness.get_by_label("Books").click();
    harness.run();
    assert!(harness.query_by_label("Mangas").is_none());
}

#[test]
fn the_selected_filter_is_marked_in_the_sidebar() {
    let mut vm = library();
    vm.filter = Filter::Category("Books".into());
    let mut harness = sidebar(vm);

    harness.run();

    assert_eq!(
        harness.get_by_label("Books").accesskit_node().toggled(),
        Some(egui::accesskit::Toggled::True)
    );
    assert_eq!(
        harness
            .get_by_label("All Torrents, 3")
            .accesskit_node()
            .toggled(),
        Some(egui::accesskit::Toggled::False)
    );
}

#[test]
fn a_closed_category_is_marked_while_a_child_of_it_is_the_filter() {
    let mut vm = library();
    vm.filter = Filter::Category("Books/Mangas".into());
    let mut harness = sidebar(vm);

    harness.run();

    assert_eq!(
        harness.get_by_label("Books").accesskit_node().toggled(),
        Some(egui::accesskit::Toggled::True)
    );
}

#[test]
fn uncategorized_shows_only_while_a_torrent_has_no_category() {
    let mut harness = sidebar(library());
    harness.run();
    harness.get_by_label("Uncategorized");

    let mut harness = sidebar(view_model(
        vec![with_category("aa", "Dune", "Books")],
        &["Books"],
    ));
    harness.run();
    assert!(harness.query_by_label("Uncategorized").is_none());
}

#[test]
fn a_torrent_seeding_with_nobody_downloading_reads_seeding() {
    let mut harness = list(view_model(
        vec![torrent("aa", "Alpha", State::StalledUp)],
        &[],
    ));

    harness.run();

    harness.get_by_label("Seeding");
    assert!(harness.query_by_label("Seeding, idle").is_none());
}

#[test]
fn a_download_that_is_not_moving_says_so_in_place_of_the_bar() {
    let mut harness = list(view_model(
        vec![torrent("aa", "Alpha", State::StalledDl)],
        &[],
    ));

    harness.run();

    harness.get_by_role_and_label(Role::Label, "Stalled");
    harness.get_by_label("40%");
    assert!(harness.query_by_role(Role::ProgressIndicator).is_none());
}

#[test]
fn a_narrow_status_cell_leaves_the_percent_out_whole() {
    let mut harness = list(view_model(
        vec![
            torrent("aa", "Alpha", State::StalledDl),
            torrent("bb", "Bravo", State::Downloading),
        ],
        &[],
    ));
    harness.set_size(egui::vec2(560.0, 400.0));

    harness.run();

    harness.get_by_role_and_label(Role::Label, "Stalled");
    harness.get_by_role(Role::ProgressIndicator);
    assert!(harness.query_by_label("40%").is_none());
}

#[test]
fn status_lists_only_the_states_some_torrent_is_in() {
    let mut harness = sidebar(three_rows());

    harness.run();

    harness.get_by_label("Downloading, 3");
    harness.get_by_label("Stopped");
    assert!(harness.query_by_label("Seeding").is_none());
    harness.get_by_label("Stopped").click();
    harness.run();
    assert_eq!(
        harness.state().actions,
        [Action::SelectFilter(Filter::State(StateFilter::Stopped))]
    );
}

fn all_seeding() -> ViewModel {
    view_model(
        vec![
            torrent("aa", "Alpha", State::Uploading),
            torrent("bb", "Bravo", State::StalledUp),
        ],
        &[],
    )
}

#[test]
fn status_hides_while_every_torrent_seeds() {
    let mut harness = sidebar(all_seeding());

    harness.run();

    assert!(harness.query_by_label("Status").is_none());
    assert!(harness.query_by_label("Seeding").is_none());
}

#[test]
fn status_stays_while_its_filter_is_the_one_chosen() {
    let mut vm = all_seeding();
    vm.filter = Filter::State(StateFilter::Seeding);
    let mut harness = sidebar(vm);

    harness.run();

    harness.get_by_label("Status");
    harness.get_by_label("Seeding");
}

#[test]
fn status_comes_back_once_a_torrent_stops_seeding() {
    let mut vm = all_seeding();
    vm.snapshot = view_model(
        vec![
            torrent("aa", "Alpha", State::Uploading),
            torrent("bb", "Bravo", State::StoppedUp),
        ],
        &[],
    )
    .snapshot;
    let mut harness = sidebar(vm);

    harness.run();

    harness.get_by_label("Status");
    harness.get_by_label("Stopped");
}

#[test]
fn tags_wait_folded_until_their_title_is_clicked() {
    let mut harness = sidebar(view_model(vec![tagged("aa", "Alpha", "library")], &[]));
    harness.run();

    assert!(harness.query_by_label("library").is_none());
    harness.get_by_label("Tags").click();
    harness.run();
    harness.get_by_label("library").click();
    harness.run();

    assert_eq!(
        harness.state().actions,
        [Action::SelectFilter(Filter::Tag("library".into()))]
    );
}

#[test]
fn the_window_menu_reaches_the_limits_the_log_and_the_settings() {
    let mut harness = sidebar(three_rows());

    for label in ["Alternative Speed Limits", "Log", "Settings…"] {
        harness.get_by_label("seedfast Menu").click();
        harness.run();
        harness.get_by_label(label).click();
        harness.run();
    }

    assert_eq!(
        harness.state().actions,
        [
            Action::SetAltLimits(true),
            Action::ToggleLog,
            Action::OpenSettings
        ]
    );
}

/// The sidebar draws first, so its row comes before a cell with the same text.
fn sidebar_row(harness: &Harness<'static, Frame>, label: &str) -> egui::Pos2 {
    let row = harness.get_all_by_label(label).next().unwrap();
    row.rect().center()
}

fn drag(harness: &mut Harness<'static, Frame>, from: &str, to: egui::Pos2) {
    let start = harness.get_by_label(from).rect().center();
    harness.drag_at(start);
    harness.run();
    harness.hover_at(start + egui::vec2(0.0, 6.0));
    harness.run();
    harness.hover_at(to);
    harness.run();
    harness.drop_at(to);
    harness.run();
}

#[test]
fn dropping_a_torrent_on_a_category_moves_it_there() {
    let mut harness = window(library());
    let books = sidebar_row(&harness, "Books");

    drag(&mut harness, "Alien", books);

    assert_eq!(
        harness.state().actions,
        [Action::Op(Op::SetCategory {
            hashes: hashes(&["cc"]),
            category: "Books".into()
        })]
    );
}

#[test]
fn dropping_a_selected_torrent_takes_the_whole_selection() {
    let mut vm = library();
    vm.selection = set(&["aa", "cc"]);
    let mut harness = window(vm);
    let books = sidebar_row(&harness, "Books");

    drag(&mut harness, "Alien", books);

    assert_eq!(
        harness.state().actions,
        [Action::Op(Op::SetCategory {
            hashes: hashes(&["aa", "cc"]),
            category: "Books".into()
        })]
    );
}

#[test]
fn dropping_a_torrent_below_another_reorders_the_list() {
    let mut harness = list(three_rows());
    let charlie = harness.get_by_label("Charlie").rect();

    drag(
        &mut harness,
        "Alpha",
        charlie.center() + egui::vec2(0.0, 6.0),
    );

    assert_eq!(
        harness.state().actions,
        [Action::Reorder {
            hashes: hashes(&["aa"]),
            target: "cc".into(),
            after: true
        }]
    );
}

#[test]
fn dropping_a_category_on_another_moves_it_inside() {
    let mut harness = sidebar(view_model(Vec::new(), &["Books", "Games"]));
    let games = harness.get_by_label("Games").rect().center();

    drag(&mut harness, "Books", games);

    assert_eq!(
        harness.state().actions,
        [Action::MoveCategory {
            from: "Books".into(),
            parent: "Games".into()
        }]
    );
}

#[test]
fn a_category_cannot_be_dropped_on_its_own_parent() {
    let mut vm = library();
    vm.filter = Filter::Category("Books".into());
    let mut harness = sidebar(vm);
    harness.get_by_label("Books").click();
    harness.run();
    harness.state_mut().actions.clear();
    let books = harness.get_by_label("Books").rect().center();

    drag(&mut harness, "Mangas", books);

    assert_eq!(harness.state().actions, []);
}

#[test]
fn the_rows_follow_the_order_they_were_dragged_into() {
    let mut vm = three_rows();
    vm.sort.manual = true;
    vm.order = hashes(&["cc", "aa"]).into();

    assert_eq!(names(&vm.visible()), ["Charlie", "Alpha", "Bravo"]);
}

#[test]
fn space_stops_the_selection_and_starts_it_when_it_is_stopped() {
    let mut vm = three_rows();
    vm.selection = set(&["aa", "bb"]);
    let mut harness = list(vm);
    harness.key_press(egui::Key::Space);
    harness.run();
    assert_eq!(
        harness.state().actions,
        [Action::Op(Op::Stop(hashes(&["aa", "bb"])))]
    );

    let mut vm = three_rows();
    vm.selection = set(&["cc"]);
    let mut harness = list(vm);
    harness.key_press(egui::Key::Space);
    harness.run();
    assert_eq!(
        harness.state().actions,
        [Action::Op(Op::Start(hashes(&["cc"])))]
    );
}

#[test]
fn delete_asks_and_the_arrows_move_the_selection() {
    let mut vm = three_rows();
    vm.selection = set(&["bb"]);
    let mut harness = list(vm);

    harness.key_press(egui::Key::Delete);
    harness.run();
    harness.key_press(egui::Key::ArrowDown);
    harness.run();

    assert_eq!(
        harness.state().actions,
        [
            Action::AskDelete(hashes(&["bb"])),
            Action::SetSelection(set(&["cc"]))
        ]
    );
}

#[test]
fn the_keys_rest_while_something_covers_the_list() {
    let mut vm = three_rows();
    vm.selection = set(&["bb"]);
    vm.deleting = Some(hashes(&["bb"]));
    let mut harness = list(vm);

    harness.key_press(egui::Key::Space);
    harness.key_press(egui::Key::Delete);
    harness.run();

    assert_eq!(harness.state().actions, []);
}

#[test]
fn the_toolbar_names_what_the_list_shows() {
    let mut vm = library();
    vm.filter = Filter::Category("Books/Mangas".into());
    let mut harness = toolbar(vm);

    harness.run();

    harness.get_by_label("Mangas");
}

#[test]
fn the_add_button_asks_to_add_a_torrent() {
    let mut harness = toolbar(three_rows());

    harness.get_by_label("Add Torrent…").click();
    harness.run();

    assert_eq!(harness.state().actions, [Action::OpenAdd]);
}

#[test]
fn the_header_has_no_buttons_for_the_selection() {
    let mut vm = three_rows();
    vm.selection = set(&["aa", "cc"]);
    let mut harness = toolbar(vm);

    harness.run();

    for label in ["Resume", "Stop", "Remove"] {
        assert!(harness.query_by_label(label).is_none(), "{label}");
    }
}

fn search_field<'a>(harness: &'a Harness<'static, Frame>) -> Option<egui_kittest::Node<'a>> {
    harness.query_by_role_and_label(Role::TextInput, "Search")
}

fn type_over(harness: &mut Harness<'static, Frame>, text: &str) {
    harness.event(egui::Event::Text(text.to_owned()));
    harness.run();
}

fn searches(actions: &[Action]) -> Vec<&str> {
    actions
        .iter()
        .filter_map(|action| match action {
            Action::Search(text) => Some(text.as_str()),
            _ => None,
        })
        .collect()
}

#[test]
fn the_search_is_a_button_until_it_is_asked_for() {
    let mut harness = toolbar(three_rows());

    harness.run();

    harness.get_by_role_and_label(Role::Button, "Search");
    assert!(search_field(&harness).is_none());
}

#[test]
fn clicking_the_search_button_opens_the_field() {
    let mut harness = toolbar(three_rows());

    harness
        .get_by_role_and_label(Role::Button, "Search")
        .click();
    harness.run();
    search_field(&harness).unwrap().type_text("br");
    harness.run();

    assert_eq!(
        harness.state().actions.last(),
        Some(&Action::Search("br".into()))
    );
}

#[test]
fn ctrl_f_opens_the_search_field() {
    let mut harness = window(three_rows());

    harness.key_press_modifiers(Modifiers::COMMAND, egui::Key::F);
    harness.run();

    assert!(search_field(&harness).is_some());
}

#[test]
fn typing_over_the_list_searches_for_what_was_typed() {
    let mut harness = window(three_rows());

    type_over(&mut harness, "b");

    assert_eq!(harness.state().actions, [Action::Search("b".into())]);
    assert!(search_field(&harness).is_some());
}

#[test]
fn typing_under_a_dialog_does_not_search() {
    let mut vm = three_rows();
    vm.deleting = Some(hashes(&["bb"]));
    let mut harness = window(vm);

    type_over(&mut harness, "b");

    assert_eq!(searches(&harness.state().actions), [] as [&str; 0]);
}

#[test]
fn space_over_the_list_does_not_search() {
    let mut harness = window(three_rows());

    type_over(&mut harness, " ");

    assert_eq!(searches(&harness.state().actions), [] as [&str; 0]);
}

#[test]
fn a_set_search_keeps_the_field_open() {
    let mut vm = three_rows();
    vm.search = "br".into();
    let mut harness = toolbar(vm);

    harness.run();

    assert!(search_field(&harness).is_some());
}

#[test]
fn escape_empties_the_search() {
    let mut vm = three_rows();
    vm.search = "br".into();
    let mut harness = toolbar(vm);
    search_field(&harness).unwrap().focus();
    harness.run();

    harness.key_press(egui::Key::Escape);
    harness.run();

    assert_eq!(
        harness.state().actions.last(),
        Some(&Action::Search(String::new()))
    );
}

#[test]
fn an_empty_search_field_closes_when_it_loses_the_keyboard() {
    let mut harness = toolbar(three_rows());
    harness
        .get_by_role_and_label(Role::Button, "Search")
        .click();
    harness.run();

    harness.key_press(egui::Key::Escape);
    harness.run();

    harness.get_by_role_and_label(Role::Button, "Search");
    assert!(search_field(&harness).is_none());
    assert_eq!(harness.state().actions, []);
}

#[test]
fn a_selected_row_the_search_hides_is_left_alone() {
    let mut vm = three_rows();
    vm.selection = set(&["aa", "bb"]);
    vm.search = "alp".into();
    let mut harness = list(vm);

    harness.key_press(egui::Key::Delete);
    harness.run();

    assert_eq!(
        harness.state().actions,
        [Action::AskDelete(hashes(&["aa"]))]
    );
}

const MAGNET: &str = "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567";

fn paste(harness: &mut Harness<'static, Frame>, text: &str) {
    harness.event(egui::Event::Paste(text.to_owned()));
    harness.run();
}

#[test]
fn a_magnet_pasted_over_the_list_asks_to_add_it() {
    let mut harness = window(three_rows());

    paste(&mut harness, &format!("{MAGNET}\n"));

    assert_eq!(harness.state().actions, [Action::AddMagnet(MAGNET.into())]);
}

#[test]
fn pasted_text_that_is_no_magnet_is_left_alone() {
    let mut harness = window(three_rows());

    paste(&mut harness, "groceries: milk, eggs");

    assert_eq!(harness.state().actions, []);
}

#[test]
fn a_magnet_pasted_in_the_search_field_stays_there() {
    let mut harness = window(three_rows());
    harness
        .get_by_role_and_label(Role::Button, "Search")
        .click();
    harness.run();

    paste(&mut harness, MAGNET);

    assert_eq!(harness.state().actions, [Action::Search(MAGNET.into())]);
}

#[test]
fn a_magnet_pasted_under_a_dialog_is_left_alone() {
    let mut vm = three_rows();
    vm.deleting = Some(hashes(&["bb"]));
    let mut harness = window(vm);

    paste(&mut harness, MAGNET);

    assert_eq!(harness.state().actions, []);
}

#[test]
fn typing_in_the_search_field_emits_the_text() {
    let mut harness = toolbar(three_rows());
    harness
        .get_by_role_and_label(Role::Button, "Search")
        .click();
    harness.run();

    search_field(&harness).unwrap().type_text("br");
    harness.run();

    assert_eq!(
        harness.state().actions.last(),
        Some(&Action::Search("br".into()))
    );
}

#[test]
fn an_error_shows_in_the_toolbar_and_can_be_dismissed() {
    let mut vm = three_rows();
    vm.error = Some("The folder is not writable".into());
    let mut harness = toolbar(vm);

    harness.run();
    harness.get_by_label("The folder is not writable");
    harness.get_by_label("Dismiss").click();
    harness.run();

    assert_eq!(harness.state().actions, [Action::DismissError]);
}

#[test]
fn ctrl_click_adds_a_row_to_the_selection() {
    let mut vm = three_rows();
    vm.selection = set(&["aa"]);
    let mut harness = list(vm);

    harness
        .get_by_label("Charlie")
        .click_modifiers(Modifiers::COMMAND);
    harness.run();

    assert_eq!(
        harness.state().actions,
        [Action::SetSelection(set(&["aa", "cc"]))]
    );
}

#[test]
fn ctrl_click_on_a_selected_row_takes_it_out() {
    let mut vm = three_rows();
    vm.selection = set(&["aa", "bb"]);
    let mut harness = list(vm);

    harness
        .get_by_label("Alpha")
        .click_modifiers(Modifiers::COMMAND);
    harness.run();

    assert_eq!(
        harness.state().actions,
        [Action::SetSelection(set(&["bb"]))]
    );
}

#[test]
fn a_plain_click_shows_that_torrent() {
    let mut vm = three_rows();
    vm.selection = set(&["aa", "bb"]);
    let mut harness = list(vm);

    harness.get_by_label("Charlie").click();
    harness.run();

    assert_eq!(harness.state().actions, [Action::ShowDetail("cc".into())]);
}

#[test]
fn shift_click_selects_the_rows_between() {
    let mut harness = list(three_rows());

    harness.get_by_label("Alpha").click();
    harness.run();
    harness
        .get_by_label("Charlie")
        .click_modifiers(Modifiers::SHIFT);
    harness.run();

    assert_eq!(
        harness.state().actions.last(),
        Some(&Action::SetSelection(set(&["aa", "bb", "cc"])))
    );
}

#[test]
fn the_row_menu_acts_on_the_selection() {
    let mut vm = three_rows();
    vm.selection = set(&["aa", "bb"]);
    let mut harness = list(vm);

    harness.get_by_label("Alpha").click_secondary();
    harness.run();
    harness.get_by_label("Stop").click();
    harness.run();

    assert_eq!(
        harness.state().actions,
        [Action::Op(Op::Stop(hashes(&["aa", "bb"])))]
    );
}

#[test]
fn the_row_menu_on_an_unselected_row_selects_it_and_acts_on_it() {
    let mut vm = three_rows();
    vm.selection = set(&["aa"]);
    let mut harness = list(vm);

    harness.get_by_label("Bravo").click_secondary();
    harness.run();
    harness.get_by_label("Recheck").click();
    harness.run();

    assert_eq!(
        harness.state().actions,
        [
            Action::SetSelection(set(&["bb"])),
            Action::Op(Op::Recheck(hashes(&["bb"])))
        ]
    );
}

#[test]
fn the_row_menu_sets_a_category_from_the_known_ones() {
    let mut vm = view_model(
        vec![torrent("aa", "Alpha", State::Downloading)],
        &["Books", "Books/Mangas"],
    );
    vm.selection = set(&["aa"]);
    let mut harness = list(vm);

    harness.get_by_label("Alpha").click_secondary();
    harness.run();
    harness.get_by_label("Set Category…").click();
    harness.run();
    harness.get_by_label("Books/Mangas").click();
    harness.run();

    assert_eq!(
        harness.state().actions,
        [Action::Op(Op::SetCategory {
            hashes: hashes(&["aa"]),
            category: "Books/Mangas".into(),
        })]
    );
}

/// Alpha has "keep", Bravo has "new"; the menu is open on Alpha's tag page.
fn tag_page() -> Harness<'static, Frame> {
    let mut harness = list(view_model(
        vec![tagged("aa", "Alpha", "keep"), tagged("bb", "Bravo", "new")],
        &[],
    ));
    harness.get_by_label("Alpha").click_secondary();
    harness.run();
    harness.get_by_label("Tags…").click();
    harness.run();
    harness
}

#[test]
fn the_tag_page_is_as_wide_as_the_menu() {
    let mut harness = list(three_rows());
    harness.get_by_label("Alpha").click_secondary();
    harness.run();
    harness.get_by_label("Tags…").click();
    harness.run();

    let back = harness.get_by_label("Back").rect();
    let field = harness.get_by_label("New tag").rect();
    assert!(back.width() <= 220.0, "{back:?}");
    assert!(field.left() > back.left() && field.right() < back.right());
    assert!(field.width() > back.width() - 24.0, "{field:?} {back:?}");
}

#[test]
fn the_tag_page_keeps_its_width_while_it_stays_open() {
    let mut harness = list(three_rows());
    harness.get_by_label("Alpha").click_secondary();
    harness.run();
    harness.get_by_label("Tags…").click();
    harness.run();
    let before = harness.get_by_label("Back").rect().width();

    harness.run_steps(30);

    let after = harness.get_by_label("Back").rect().width();
    assert!((after - before).abs() < 0.5, "{before} became {after}");
}

#[test]
fn the_row_menu_takes_off_a_tag_the_row_has() {
    let mut harness = tag_page();

    harness.get_by_label("keep").click();
    harness.run();

    assert_eq!(
        harness.state().actions.last(),
        Some(&Action::Op(Op::RemoveTags {
            hashes: hashes(&["aa"]),
            tags: set(&["keep"]),
        }))
    );
    assert!(harness.query_by_label("Back").is_none());
}

#[test]
fn the_row_menu_adds_a_tag_the_row_lacks() {
    let mut harness = tag_page();

    harness.get_by_label("new").click();
    harness.run();

    assert_eq!(
        harness.state().actions.last(),
        Some(&Action::Op(Op::AddTags {
            hashes: hashes(&["aa"]),
            tags: set(&["new"]),
        }))
    );
    assert!(harness.query_by_label("Back").is_none());
}

#[test]
fn the_row_menu_asks_before_deleting_and_picks_a_folder_for_move() {
    let mut harness = list(three_rows());

    harness.get_by_label("Bravo").click_secondary();
    harness.run();
    harness.get_by_label("Delete…").click();
    harness.run();
    harness.get_by_label("Bravo").click_secondary();
    harness.run();
    harness.get_by_label("Move Data…").click();
    harness.run();

    let actions = &harness.state().actions;
    assert!(actions.contains(&Action::AskDelete(hashes(&["bb"]))));
    assert!(
        actions.contains(&Action::PickFolder(ui::FolderPurpose::Move(hashes(&[
            "bb"
        ]))))
    );
}

#[test]
fn opening_a_folder_falls_back_to_the_save_path_while_the_content_is_not_a_folder() {
    let mut harness = list(three_rows());

    harness.get_by_label("Alpha").click_secondary();
    harness.run();
    harness.get_by_label("Open Folder").click();
    harness.run();

    assert_eq!(
        harness.state().actions.last(),
        Some(&Action::OpenFolder("/home/ada/Downloads".into()))
    );
}

#[test]
fn show_details_in_the_row_menu_opens_the_detail() {
    let mut harness = list(three_rows());

    harness.get_by_label("Alpha").click_secondary();
    harness.run();
    harness.get_by_label("Show Details").click();
    harness.run();

    assert_eq!(
        harness.state().actions.last(),
        Some(&Action::ShowDetail("aa".into()))
    );
}

#[test]
fn delete_asks_about_files() {
    let mut vm = three_rows();
    vm.deleting = Some(hashes(&["aa"]));
    let mut harness = harness(vm, |ui, vm| {
        ui::delete::show(ui, vm, vm.deleting.as_deref().unwrap())
    });

    harness.get_by_label("Delete").click();
    harness.run();

    assert_eq!(
        harness.state().actions,
        [Action::ConfirmDelete { with_files: false }]
    );
}

#[test]
fn ticking_the_files_box_deletes_the_files_too() {
    let mut vm = three_rows();
    vm.deleting = Some(hashes(&["aa", "bb"]));
    let mut harness = harness(vm, |ui, vm| {
        ui::delete::show(ui, vm, vm.deleting.as_deref().unwrap())
    });
    harness.run();

    harness.get_by_label("Delete 2 torrents?");
    harness.get_by_label("Also delete the files").click();
    harness.run();
    harness.get_by_label("Delete").click();
    harness.run();

    assert_eq!(
        harness.state().actions,
        [Action::ConfirmDelete { with_files: true }]
    );
}

#[test]
fn cancel_keeps_the_torrents() {
    let mut vm = three_rows();
    vm.deleting = Some(hashes(&["aa"]));
    let mut harness = harness(vm, |ui, vm| {
        ui::delete::show(ui, vm, vm.deleting.as_deref().unwrap())
    });
    harness.run();

    harness.get_by_label("Delete Alpha?");
    harness.get_by_label("Cancel").click();
    harness.run();

    assert_eq!(harness.state().actions, [Action::CancelDelete]);
}

fn column_names(actions: &[Action]) -> Vec<Column> {
    let Some(Action::SetColumns(columns)) = actions.last() else {
        panic!("no SetColumns in {actions:?}");
    };
    columns.clone()
}

#[test]
fn every_column_stays_inside_the_window() {
    let mut vm = three_rows();
    vm.columns = Column::ALL.to_vec();
    let mut harness = list(vm);

    harness.run();

    let widest = harness
        .query_all_by_role(Role::Label)
        .map(|label| label.rect().right())
        .fold(0.0, f32::max);
    assert!(widest > 0.0 && widest <= 900.0, "{widest}");
}

#[test]
fn column_order_persists() {
    let mut harness = list(three_rows());

    harness.get_by_label("Ratio").click_secondary();
    harness.run();
    harness.get_by_label("Move Left").click();
    harness.run();

    let columns = column_names(&harness.state().actions);
    let mut expected = Column::DEFAULT.to_vec();
    expected.swap(4, 5);
    assert_eq!(columns, expected);
}

#[test]
fn a_column_can_be_hidden_and_a_hidden_one_shown() {
    let mut harness = list(three_rows());

    harness.get_by_label("Ratio").click_secondary();
    harness.run();
    harness.get_by_label("Hide Ratio").click();
    harness.run();
    let hidden = column_names(&harness.state().actions);

    harness.get_by_label("Status").click_secondary();
    harness.run();
    harness.get_by_label("Show Seeds").click();
    harness.run();
    let shown = column_names(&harness.state().actions);

    assert!(!hidden.contains(&Column::Ratio));
    assert_eq!(shown.last(), Some(&Column::Seeds));
}

#[test]
fn the_name_column_cannot_be_hidden() {
    let mut harness = list(three_rows());

    harness.get_by_label("Name").click_secondary();
    harness.run();

    assert!(harness.query_by_label("Hide Name").is_none());
}

#[test]
fn a_shown_column_appears_in_the_list() {
    let mut vm = three_rows();
    vm.columns.push(Column::Seeds);
    vm.columns.push(Column::SavePath);
    let mut harness = list(vm);

    harness.run();

    harness.get_by_label("Seeds");
    harness.get_by_label("Save path");
}

#[test]
fn header_click_sorts() {
    let mut harness = list(three_rows());

    harness.get_by_label("Size").click();
    harness.run();

    assert_eq!(harness.state().actions, [Action::SortBy(Column::Size)]);
}

fn sized(hash: &str, name: &str, size: u64) -> Torrent {
    Torrent {
        size,
        ..torrent(hash, name, State::Downloading)
    }
}

fn names(rows: &[&Torrent]) -> Vec<String> {
    rows.iter().map(|t| t.name.clone()).collect()
}

#[test]
fn sort_orders_numbers_numerically() {
    let (nine, ten, hundred) = (
        sized("a", "nine", 9),
        sized("b", "ten", 10),
        sized("c", "hundred", 100),
    );
    let mut rows = vec![&hundred, &nine, &ten];
    let ascending = Sort {
        column: Column::Size,
        descending: false,
        manual: false,
    };

    ui::list::sort(&mut rows, ascending);
    assert_eq!(names(&rows), ["nine", "ten", "hundred"]);

    ui::list::sort(
        &mut rows,
        Sort {
            descending: true,
            ..ascending
        },
    );
    assert_eq!(names(&rows), ["hundred", "ten", "nine"]);
}

#[test]
fn sort_by_name_ignores_case() {
    let (upper, lower, other) = (
        sized("a", "Banana", 1),
        sized("b", "apple", 1),
        sized("c", "cherry", 1),
    );
    let mut rows = vec![&upper, &other, &lower];

    ui::list::sort(
        &mut rows,
        Sort {
            column: Column::Name,
            descending: false,
            manual: false,
        },
    );

    assert_eq!(names(&rows), ["apple", "Banana", "cherry"]);
}

#[test]
fn sort_keeps_the_order_of_equal_rows_in_both_directions() {
    let (first, second, third) = (
        sized("a", "first", 5),
        sized("b", "second", 5),
        sized("c", "third", 1),
    );
    let mut rows = vec![&first, &second, &third];

    ui::list::sort(
        &mut rows,
        Sort {
            column: Column::Size,
            descending: true,
            manual: false,
        },
    );

    assert_eq!(names(&rows), ["first", "second", "third"]);
}

#[test]
fn sort_puts_an_unknown_eta_last() {
    let soon = Torrent {
        eta: Some(60),
        ..torrent("a", "soon", State::Downloading)
    };
    let later = Torrent {
        eta: Some(3600),
        ..torrent("b", "later", State::Downloading)
    };
    let never = torrent("c", "never", State::StalledDl);
    let mut rows = vec![&never, &later, &soon];

    ui::list::sort(
        &mut rows,
        Sort {
            column: Column::Eta,
            descending: false,
            manual: false,
        },
    );

    assert_eq!(names(&rows), ["soon", "later", "never"]);
}

#[test]
fn the_list_follows_the_sort_in_the_view_model() {
    let mut vm = view_model(vec![sized("a", "big", 100), sized("b", "small", 9)], &[]);
    vm.sort = Sort {
        column: Column::Size,
        descending: false,
        manual: false,
    };

    assert_eq!(names(&vm.visible()), ["small", "big"]);
}

#[test]
fn an_empty_list_offers_to_add_a_torrent() {
    let mut harness = list(view_model(Vec::new(), &[]));

    harness.run();
    harness.get_by_label("No torrents");
    harness.get_by_label("Add Torrent…").click();
    harness.run();

    assert_eq!(harness.state().actions, [Action::OpenAdd]);
}

const IMPORT: &str = "Import from qBittorrent";

fn empty_with_qbittorrent(running: bool) -> ViewModel {
    let mut vm = view_model(Vec::new(), &[]);
    vm.import_source = Some(qbittorrent(running));
    vm
}

#[test]
fn an_empty_list_offers_the_import_when_qbittorrent_is_found() {
    let mut harness = list(empty_with_qbittorrent(false));

    harness.run();
    harness.get_by_label("Bring your torrents from qBittorrent");
    harness.get_by_label("Found 6 torrents and 10 categories.");
    harness.get_by_label(IMPORT).click();
    harness.run();

    assert_eq!(
        harness.state().actions,
        [Action::Import(qbittorrent(false).bt_backup.clone())]
    );
}

#[test]
fn the_import_offer_keeps_add_torrent_beside_it() {
    let mut harness = list(empty_with_qbittorrent(false));

    harness.run();
    harness.get_by_label("Add Torrent…").click();
    harness.run();

    assert_eq!(harness.state().actions, [Action::OpenAdd]);
}

#[test]
fn the_import_offer_counts_one_of_each_in_the_singular() {
    let mut vm = view_model(Vec::new(), &[]);
    vm.import_source = Some(std::sync::Arc::new(seedfast_core::import::Source {
        torrents: 1,
        categories: 1,
        ..(*qbittorrent(false)).clone()
    }));
    let mut harness = list(vm);

    harness.run();

    harness.get_by_label("Found 1 torrent and 1 category.");
}

#[test]
fn the_import_offer_leaves_out_categories_when_there_are_none() {
    let mut vm = view_model(Vec::new(), &[]);
    vm.import_source = Some(std::sync::Arc::new(seedfast_core::import::Source {
        categories_file: None,
        categories: 0,
        ..(*qbittorrent(false)).clone()
    }));
    let mut harness = list(vm);

    harness.run();

    harness.get_by_label("Found 6 torrents.");
}

#[test]
fn a_search_or_a_filter_hides_the_import_offer() {
    let mut searching = empty_with_qbittorrent(false);
    searching.search = "dune".into();
    let mut filtered = empty_with_qbittorrent(false);
    filtered.filter = Filter::Uncategorized;

    for vm in [searching, filtered] {
        let mut harness = list(vm);
        harness.run();

        assert!(harness.query_by_label(IMPORT).is_none());
        harness.get_by_label("No torrents");
    }
}

#[test]
fn the_import_offer_says_so_while_the_import_runs() {
    let mut vm = empty_with_qbittorrent(false);
    vm.import = Some(ImportView::Running);
    let mut harness = list(vm);

    harness.run_steps(5);

    harness.get_by_label("Importing…");
    assert!(harness.query_by_label(IMPORT).is_none());
}

#[test]
fn the_import_offer_warns_while_qbittorrent_looks_open() {
    let mut harness = list(empty_with_qbittorrent(true));

    harness.run();

    harness.get_by_label(
        "qBittorrent looks open. Quit it first, or both will download the same files.",
    );
    harness.get_by_label(IMPORT);
}

#[test]
fn a_filter_without_a_match_says_so() {
    let mut vm = three_rows();
    vm.filter = Filter::Tag("nothing".into());
    let mut harness = list(vm);

    harness.run();

    harness.get_by_label("No matching torrents");
    assert!(harness.query_by_label("Alpha").is_none());
}

#[test]
fn a_status_shows_its_words_and_the_percent_done() {
    let mut harness = list(three_rows());

    harness.run();

    assert_eq!(harness.get_all_by_label("Downloading").count(), 2);
    harness.get_by_label("Stopped");
    assert_eq!(harness.get_all_by_label("40%").count(), 3);
}
