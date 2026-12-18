#![allow(clippy::unwrap_used, clippy::expect_used)]

use seedfast_core::model::{Filter, Model, State, StateFilter, Torrent};
use serde_json::{Value, json};

const SAMPLE: &str = "dbfd0073529943ee4eb1d0e34f0645cec53be4bb";
const BUNNY: &str = "dd8255ecdc7ca55fb0bbf81323d87062db1f6d1c";

fn fixture(name: &str) -> Value {
    serde_json::from_str(&seedfast_testkit::fixture(name)).unwrap()
}

fn full_model() -> Model {
    let mut model = Model::default();
    model.apply(&fixture("maindata_full"));
    model
}

fn names(model: &Model) -> Vec<String> {
    let mut names: Vec<String> = model.torrents().map(|t| t.name).collect();
    names.sort();
    names
}

#[test]
fn full_update_fills_the_model() {
    let model = full_model();

    assert_eq!(names(&model), ["Big Buck Bunny", "sample"]);
    assert_eq!(model.rid(), 3);
    let bunny = model.get(BUNNY).unwrap();
    assert_eq!(bunny.state, State::MetaDl);
    assert_eq!(bunny.category, "Movies");
    assert_eq!(bunny.tags, ["library"]);
    assert_eq!(bunny.eta, None);
    assert_eq!(bunny.completion_on, None);
    let sample = model.get(SAMPLE).unwrap();
    assert_eq!(sample.state, State::StalledUp);
    assert_eq!(sample.hash, SAMPLE);
    assert!(sample.completion_on.is_some());
    assert_eq!(model.tags(), ["library", "stalled"]);
    assert_eq!(model.server().connection_status, "firewalled");
}

#[test]
fn partial_update_merges_fields() {
    let mut model = full_model();

    model.apply(&json!({"rid": 4, "torrents": {BUNNY: {"progress": 0.5}}}));

    let bunny = model.get(BUNNY).unwrap();
    assert_eq!(bunny.name, "Big Buck Bunny");
    assert!((bunny.progress - 0.5).abs() < f64::EPSILON);
    assert_eq!(model.rid(), 4);
}

#[test]
fn removed_items_leave() {
    let mut model = full_model();

    model.apply(&json!({
        "rid": 4,
        "torrents_removed": [BUNNY],
        "categories_removed": ["Movies"],
        "tags_removed": ["stalled"],
        "trackers_removed": ["http://127.0.0.1:1/announce"],
    }));

    assert_eq!(names(&model), ["sample"]);
    assert!(model.categories().iter().all(|node| node.path != "Movies"));
    assert_eq!(model.tags(), ["library"]);
    assert!(model.trackers().is_empty());
}

#[test]
fn full_update_replaces_instead_of_merging() {
    let mut model = full_model();

    model.apply(&json!({
        "rid": 1,
        "full_update": true,
        "torrents": {SAMPLE: {"name": "sample", "state": "uploading"}},
    }));

    assert_eq!(names(&model), ["sample"]);
    assert!(model.categories().is_empty());
    assert!(model.tags().is_empty());
    assert_eq!(model.rid(), 1);
}

fn torrent_in(hash: &str, category: &str) -> (String, Value) {
    (
        hash.to_owned(),
        json!({"name": hash, "category": category, "state": "stalledUP"}),
    )
}

#[test]
fn nested_categories_form_a_tree() {
    let mut model = Model::default();
    let torrents: serde_json::Map<String, Value> = [
        torrent_in("a", "Games/Switch"),
        torrent_in("b", "Games/ROMs/PSX"),
        torrent_in("c", "Games"),
        torrent_in("d", "Books"),
    ]
    .into_iter()
    .collect();
    model.apply(&json!({
        "rid": 1,
        "full_update": true,
        "categories": {
            "Games": {"name": "Games"},
            "Games/Switch": {"name": "Games/Switch"},
            "Games/ROMs/PSX": {"name": "Games/ROMs/PSX"},
            "Books": {"name": "Books"},
        },
        "torrents": torrents,
    }));

    let roots = model.categories();

    let paths: Vec<&str> = roots.iter().map(|n| n.path.as_str()).collect();
    assert_eq!(paths, ["Books", "Games"]);
    let games = &roots[1];
    assert_eq!(games.count, 3);
    let children: Vec<(&str, &str, usize)> = games
        .children
        .iter()
        .map(|n| (n.name.as_str(), n.path.as_str(), n.count))
        .collect();
    assert_eq!(
        children,
        [("ROMs", "Games/ROMs", 1), ("Switch", "Games/Switch", 1)]
    );
    let psx = &games.children[0].children[0];
    assert_eq!(
        (psx.name.as_str(), psx.path.as_str(), psx.count),
        ("PSX", "Games/ROMs/PSX", 1)
    );
}

fn torrent(state: State, dlspeed: u64, upspeed: u64) -> Torrent {
    Torrent {
        state,
        dlspeed,
        upspeed,
        category: "Games/Switch".into(),
        ..Torrent::default()
    }
}

#[test]
fn category_filter_includes_subcategories() {
    let t = torrent(State::StalledUp, 0, 0);

    assert!(Filter::Category("Games".into()).matches(&t));
    assert!(Filter::Category("Games/Switch".into()).matches(&t));
    assert!(!Filter::Category("Gam".into()).matches(&t));
    assert!(!Filter::Uncategorized.matches(&t));
}

#[test]
fn state_filters_match_the_webui() {
    use StateFilter::{Active, Completed, Downloading, Errored, Inactive, Seeding, Stopped};
    let cases: &[(State, u64, u64, &[StateFilter])] = &[
        (State::Downloading, 10, 0, &[Downloading, Active]),
        (State::ForcedDl, 10, 0, &[Downloading, Active]),
        (State::MetaDl, 0, 0, &[Downloading, Active]),
        (State::StalledDl, 0, 0, &[Downloading, Inactive]),
        (State::StalledDl, 0, 5, &[Downloading, Active]),
        (State::QueuedDl, 0, 0, &[Downloading, Inactive]),
        (State::StoppedDl, 0, 0, &[Downloading, Stopped, Inactive]),
        (State::CheckingDl, 0, 0, &[Downloading, Inactive]),
        (State::Uploading, 0, 5, &[Seeding, Completed, Active]),
        (State::ForcedUp, 0, 0, &[Seeding, Completed, Active]),
        (State::StalledUp, 0, 0, &[Seeding, Completed, Inactive]),
        (State::QueuedUp, 0, 0, &[Seeding, Completed, Inactive]),
        (State::CheckingUp, 0, 0, &[Seeding, Completed, Inactive]),
        (State::StoppedUp, 0, 0, &[Completed, Stopped, Inactive]),
        (State::Error, 0, 0, &[Inactive, Errored]),
        (State::MissingFiles, 0, 0, &[Inactive, Errored]),
        (State::Unknown, 0, 0, &[Inactive, Errored]),
        (State::Moving, 0, 0, &[Inactive]),
    ];
    let all = [
        Downloading,
        Seeding,
        Completed,
        Stopped,
        Active,
        Inactive,
        Errored,
    ];
    for (state, dl, up, expected) in cases {
        let t = torrent(*state, *dl, *up);
        let matched: Vec<StateFilter> = all
            .into_iter()
            .filter(|f| Filter::State(*f).matches(&t))
            .collect();
        assert_eq!(&matched, expected, "{state:?} dl={dl} up={up}");
    }
}

#[test]
fn unknown_state_strings_are_unknown() {
    let mut model = Model::default();
    model.apply(
        &json!({"rid": 1, "full_update": true, "torrents": {"x": {"state": "someNewState"}}}),
    );

    assert_eq!(model.get("x").unwrap().state, State::Unknown);
}

#[test]
fn tag_and_tracker_filters() {
    let model = full_model();
    let sample = model.get(SAMPLE).unwrap();
    let bunny = model.get(BUNNY).unwrap();

    assert_eq!(model.trackers(), [("127.0.0.1".to_owned(), 1)]);
    assert!(Filter::Tracker("127.0.0.1".into()).matches(&sample));
    assert!(!Filter::Tracker("127.0.0.1".into()).matches(&bunny));
    assert!(Filter::Tag("library".into()).matches(&bunny));
    assert!(Filter::Untagged.matches(&sample));
    assert!(!Filter::Untagged.matches(&bunny));
}
