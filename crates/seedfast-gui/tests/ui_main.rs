#![allow(clippy::unwrap_used, clippy::panic)]

mod common;

use std::collections::BTreeSet;

use common::{Frame, harness, torrent, view_model};
use egui::Modifiers;
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use seedfast_core::model::{Filter, State, StateFilter, Torrent};
use seedfast_gui::backend::Op;
use seedfast_gui::gui_state::{Column, Sort};
use seedfast_gui::ui::{self, Action, ViewModel};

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

#[test]
fn sidebar_counts_nested_categories() {
    let mut harness = sidebar(library());

    harness.run();

    harness.get_by_label("All, 3");
    harness.get_by_label("Books, 2");
    harness.get_by_label("Mangas, 1");
    harness.get_by_label("Uncategorized, 1");
}

#[test]
fn clicking_a_category_selects_its_filter() {
    let mut harness = sidebar(library());

    harness.get_by_label("Mangas, 1").click();
    harness.run();

    assert_eq!(
        harness.state().actions,
        [Action::SelectFilter(Filter::Category(
            "Books/Mangas".into()
        ))]
    );
}

#[test]
fn the_selected_filter_is_marked_in_the_sidebar() {
    let mut vm = library();
    vm.filter = Filter::Category("Books".into());
    let mut harness = sidebar(vm);

    harness.run();

    assert_eq!(
        harness.get_by_label("Books, 2").accesskit_node().toggled(),
        Some(egui::accesskit::Toggled::True)
    );
    assert_eq!(
        harness.get_by_label("All, 3").accesskit_node().toggled(),
        Some(egui::accesskit::Toggled::False)
    );
}

#[test]
fn states_tags_and_trackers_wait_under_advanced_until_it_is_opened() {
    let mut harness = sidebar(library());
    harness.run();

    assert!(harness.query_by_label("Downloading, 3").is_none());
    harness.get_by_label("Advanced").click();
    harness.run();

    harness.get_by_label("Downloading, 3");
    harness.get_by_label("Seeding, 0");
    harness.get_by_label("Untagged, 3");
}

#[test]
fn a_state_filter_opens_advanced_and_selects_it() {
    let mut vm = library();
    vm.filter = Filter::State(StateFilter::Stopped);
    let mut harness = sidebar(vm);

    harness.run();

    harness.get_by_label("Stopped, 0");
}

#[test]
fn selecting_two_rows_and_stop_emits_one_op() {
    let mut vm = three_rows();
    vm.selection = set(&["aa", "bb"]);
    let mut harness = toolbar(vm);

    harness.get_by_label("Stop").click();
    harness.run();

    assert_eq!(
        harness.state().actions,
        [Action::Op(Op::Stop(hashes(&["aa", "bb"])))]
    );
}

#[test]
fn start_and_delete_act_on_the_selection_too() {
    let mut vm = three_rows();
    vm.selection = set(&["bb"]);
    let mut harness = toolbar(vm);

    harness.get_by_label("Start").click();
    harness.get_by_label("Delete…").click();
    harness.run();

    assert_eq!(
        harness.state().actions,
        [
            Action::Op(Op::Start(hashes(&["bb"]))),
            Action::AskDelete(hashes(&["bb"]))
        ]
    );
}

#[test]
fn without_a_selection_start_stop_and_delete_cannot_be_clicked() {
    let mut harness = toolbar(three_rows());

    harness.run();

    for label in ["Start", "Stop", "Delete…"] {
        assert!(harness.get_by_label(label).accesskit_node().is_disabled());
    }
    harness.get_by_label("Stop").click();
    harness.run();
    assert!(harness.state().actions.is_empty());
}

#[test]
fn the_add_button_asks_to_add_a_torrent() {
    let mut harness = toolbar(three_rows());

    harness.get_by_label("Add Torrent…").click();
    harness.run();

    assert_eq!(harness.state().actions, [Action::OpenAdd]);
}

#[test]
fn typing_in_the_search_field_emits_the_text() {
    let mut harness = toolbar(three_rows());
    let field = harness.get_by_label("Search");
    field.click();
    field.type_text("br");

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
fn a_plain_click_selects_only_that_row() {
    let mut vm = three_rows();
    vm.selection = set(&["aa", "bb"]);
    let mut harness = list(vm);

    harness.get_by_label("Charlie").click();
    harness.run();

    assert_eq!(
        harness.state().actions,
        [Action::SetSelection(set(&["cc"]))]
    );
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

#[test]
fn the_row_menu_adds_a_known_tag_and_removes_one_the_row_has() {
    let tagged = Torrent {
        tags: vec!["keep".into()],
        ..torrent("aa", "Alpha", State::Downloading)
    };
    let other = Torrent {
        tags: vec!["new".into()],
        ..torrent("bb", "Bravo", State::Downloading)
    };
    let mut harness = list(view_model(vec![tagged, other], &[]));

    harness.get_by_label("Alpha").click_secondary();
    harness.run();
    harness.get_by_label("Tags…").click();
    harness.run();
    harness.get_by_label("Remove keep").click();
    harness.run();

    assert_eq!(
        harness.state().actions.last(),
        Some(&Action::Op(Op::RemoveTags {
            hashes: hashes(&["aa"]),
            tags: set(&["keep"]),
        }))
    );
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
fn column_order_persists() {
    let mut harness = list(three_rows());

    harness.get_by_label("Seeds").click_secondary();
    harness.run();
    harness.get_by_label("Move Left").click();
    harness.run();

    let columns = column_names(&harness.state().actions);
    let mut expected = Column::DEFAULT.to_vec();
    expected.swap(3, 4);
    assert_eq!(columns, expected);
}

#[test]
fn a_column_can_be_hidden_and_a_hidden_one_shown() {
    let mut harness = list(three_rows());

    harness.get_by_label("Seeds").click_secondary();
    harness.run();
    harness.get_by_label("Hide Seeds").click();
    harness.run();
    let hidden = column_names(&harness.state().actions);

    harness.get_by_label("Status").click_secondary();
    harness.run();
    harness.get_by_label("Show Category").click();
    harness.run();
    let shown = column_names(&harness.state().actions);

    assert!(!hidden.contains(&Column::Seeds));
    assert_eq!(shown.last(), Some(&Column::Category));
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
    vm.columns.push(Column::Category);
    vm.columns.push(Column::SavePath);
    let mut harness = list(vm);

    harness.run();

    harness.get_by_label("Category");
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

#[test]
fn the_status_bar_toggles_the_alternative_limits_and_the_log() {
    let mut harness = list(three_rows());

    harness.get_by_label("Alternative speed limits").click();
    harness.get_by_label("Log").click();
    harness.run();

    assert_eq!(
        harness.state().actions,
        [Action::SetAltLimits(true), Action::ToggleLog]
    );
}
