#![allow(clippy::unwrap_used)]

mod common;

use std::sync::Arc;

use common::{Frame, harness, torrent, view_model};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable as _;
use seedfast_core::engine::{FileEntry, Peer};
use seedfast_core::model::State;
use seedfast_gui::backend::Op;
use seedfast_gui::snapshot::DetailData;
use seedfast_gui::ui::detail::{downsample, show};
use seedfast_gui::ui::{Action, DetailTab, DetailView};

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

fn open(tab: DetailTab, data: Option<DetailData>, state: State) -> Harness<'static, Frame> {
    let mut vm = view_model(vec![torrent(HASH, "Ubuntu", state)], &[]);
    vm.detail = Some(DetailView {
        hash: HASH.into(),
        tab,
        data: data.map(Arc::new),
    });
    harness(vm, |ui, vm| show(ui, vm, vm.detail.as_ref().unwrap()))
}

fn with_files(files: Vec<FileEntry>) -> Harness<'static, Frame> {
    let data = DetailData {
        hash: HASH.into(),
        files,
        ..DetailData::default()
    };
    open(DetailTab::Files, Some(data), State::Downloading)
}

#[test]
fn skipping_a_file_sends_only_files() {
    let mut harness = with_files(vec![
        file(0, "a.mkv", true),
        file(1, "b.mkv", true),
        file(2, "c.mkv", true),
    ]);
    harness.get_by_label("Download b.mkv").click();
    harness.run();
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
    harness.get_by_label("Download b.mkv").click();
    harness.run();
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
    harness.get_by_label("Download a.mkv").click();
    harness.run();
    assert!(harness.state().actions.is_empty());
}

#[test]
fn back_returns_to_the_list() {
    let mut harness = open(DetailTab::General, None, State::Downloading);
    harness.get_by_label("Back").click();
    harness.run();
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
fn tabs_switch() {
    let mut harness = open(DetailTab::General, None, State::Downloading);
    harness.get_by_label("Peers").click();
    harness.run();
    assert_eq!(
        harness.state().actions,
        [Action::SelectDetailTab(DetailTab::Peers)]
    );
}

#[test]
fn missing_torrent_offers_back() {
    let vm = {
        let mut vm = view_model(Vec::new(), &[]);
        vm.detail = Some(DetailView {
            hash: HASH.into(),
            tab: DetailTab::General,
            data: None,
        });
        vm
    };
    let mut harness = harness(vm, |ui, vm| show(ui, vm, vm.detail.as_ref().unwrap()));
    harness.get_by_label("This torrent is no longer in the list");
    harness.get_by_label("Back").click();
    harness.run();
    assert_eq!(harness.state().actions, [Action::CloseDetail]);
}

#[test]
fn a_running_torrent_can_be_stopped() {
    let mut harness = open(DetailTab::General, None, State::Downloading);
    harness.get_by_label("Stop").click();
    harness.run();
    assert_eq!(
        harness.state().actions,
        [Action::Op(Op::Stop(vec![HASH.into()]))]
    );
}

#[test]
fn a_stopped_torrent_can_be_started() {
    let mut harness = open(DetailTab::General, None, State::StoppedDl);
    harness.get_by_label("Start").click();
    harness.run();
    assert_eq!(
        harness.state().actions,
        [Action::Op(Op::Start(vec![HASH.into()]))]
    );
}

#[test]
fn delete_asks_about_this_torrent() {
    let mut harness = open(DetailTab::General, None, State::Downloading);
    harness.get_by_label("Delete").click();
    harness.run();
    assert_eq!(
        harness.state().actions,
        [Action::AskDelete(vec![HASH.into()])]
    );
}

#[test]
fn open_folder_opens_the_save_path() {
    let data = DetailData {
        hash: HASH.into(),
        ..DetailData::default()
    };
    let mut harness = open(DetailTab::General, Some(data), State::Downloading);
    harness.get_by_label("Open Folder").scroll_to_me();
    harness.run();
    harness.get_by_label("Open Folder").click();
    harness.run();
    assert_eq!(
        harness.state().actions,
        [Action::OpenFolder("/home/ada/Downloads".into())]
    );
}

#[test]
fn no_peers_says_so() {
    let data = DetailData {
        hash: HASH.into(),
        ..DetailData::default()
    };
    let harness = open(DetailTab::Peers, Some(data), State::Downloading);
    harness.get_by_label("No peers connected");
}

#[test]
fn peers_list_their_address_and_client() {
    let data = DetailData {
        hash: HASH.into(),
        peers: vec![Peer {
            address: "203.0.113.7:6881".into(),
            client: Some("qBittorrent 5.0".into()),
            downloaded: 2_000_000,
            uploaded: 0,
        }],
        ..DetailData::default()
    };
    let harness = open(DetailTab::Peers, Some(data), State::Downloading);
    harness.get_by_label("203.0.113.7:6881");
    harness.get_by_label("qBittorrent 5.0");
}

#[test]
fn trackers_list_their_urls() {
    let data = DetailData {
        hash: HASH.into(),
        trackers: vec!["udp://tracker.example.org:1337/announce".into()],
        ..DetailData::default()
    };
    let harness = open(DetailTab::Trackers, Some(data), State::Downloading);
    harness.get_by_label("udp://tracker.example.org:1337/announce");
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
