#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::time::Duration;

use jiff::{Timestamp, ToSpan};
use seedfast_core::alerts::{Alert, Watch};
use seedfast_core::model::{State, Torrent};

fn at(minutes: i64) -> Timestamp {
    Timestamp::from_second(1_800_000_000).unwrap() + minutes.minutes()
}

fn torrent(hash: &str, state: State, downloaded: u64) -> Torrent {
    let progress = if state.is_complete() { 1.0 } else { 0.5 };
    Torrent {
        hash: hash.into(),
        name: format!("name of {hash}"),
        state,
        downloaded,
        progress,
        ..Torrent::default()
    }
}

fn watch() -> Watch {
    Watch::new(Duration::from_mins(30))
}

#[test]
fn first_observation_is_silent() {
    let mut watch = watch();
    let torrents = [
        torrent("done", State::StalledUp, 10),
        torrent("broken", State::Error, 0),
        torrent("missing", State::MissingFiles, 0),
        torrent("stuck", State::StalledDl, 0),
    ];

    assert_eq!(watch.observe(at(0), &torrents), []);
    assert_eq!(
        watch.observe(at(1), &torrents),
        [],
        "errors seen at baseline are not news"
    );
}

#[test]
fn finishing_alerts_once() {
    let mut watch = watch();
    watch.observe(at(0), &[torrent("a", State::Downloading, 10)]);

    let finished = watch.observe(at(1), &[torrent("a", State::Uploading, 20)]);
    let again = watch.observe(at(2), &[torrent("a", State::StalledUp, 20)]);

    assert_eq!(
        finished,
        [Alert::Finished {
            hash: "a".into(),
            name: "name of a".into()
        }]
    );
    assert_eq!(again, []);
}

#[test]
fn rechecking_or_moving_a_complete_torrent_is_not_finishing() {
    let mut watch = watch();
    watch.observe(at(0), &[torrent("a", State::StalledUp, 10)]);
    let mut checking = torrent("a", State::CheckingUp, 10);
    checking.progress = 0.2;
    let moving = Torrent {
        progress: 1.0,
        ..torrent("a", State::Moving, 10)
    };

    assert_eq!(watch.observe(at(1), &[checking]), []);
    assert_eq!(watch.observe(at(2), &[moving]), []);
    assert_eq!(
        watch.observe(at(3), &[torrent("a", State::StalledUp, 10)]),
        []
    );
}

#[test]
fn stall_alerts_after_the_threshold_once_until_progress() {
    let mut watch = watch();
    let stuck = |downloaded| [torrent("a", State::StalledDl, downloaded)];
    watch.observe(at(0), &stuck(10));

    let at_29 = watch.observe(at(29), &stuck(10));
    let at_30 = watch.observe(at(30), &stuck(10));
    let at_45 = watch.observe(at(45), &stuck(10));
    let progressed = watch.observe(at(50), &stuck(11));
    let at_79 = watch.observe(at(79), &stuck(11));
    let at_80 = watch.observe(at(80), &stuck(11));

    assert_eq!(at_29, []);
    assert_eq!(
        at_30,
        [Alert::Stalled {
            hash: "a".into(),
            name: "name of a".into(),
            minutes: 30
        }]
    );
    assert_eq!(at_45, []);
    assert_eq!(progressed, []);
    assert_eq!(at_79, []);
    assert_eq!(at_80.len(), 1);
}

#[test]
fn stopped_and_queued_torrents_never_stall() {
    let mut watch = watch();
    let idle = [
        torrent("stopped", State::StoppedDl, 0),
        torrent("queued", State::QueuedDl, 0),
        torrent("seeding", State::StalledUp, 0),
    ];
    watch.observe(at(0), &idle);

    assert_eq!(watch.observe(at(120), &idle), []);
}

#[test]
fn a_resumed_torrent_gets_the_full_threshold_again() {
    let mut watch = watch();
    watch.observe(at(0), &[torrent("a", State::StoppedDl, 0)]);
    watch.observe(at(100), &[torrent("a", State::Downloading, 0)]);

    assert_eq!(
        watch.observe(at(129), &[torrent("a", State::StalledDl, 0)]),
        []
    );
    assert_eq!(
        watch
            .observe(at(130), &[torrent("a", State::StalledDl, 0)])
            .len(),
        1
    );
}

#[test]
fn error_alerts_at_once_and_again_only_after_clearing() {
    let mut watch = watch();
    watch.observe(at(0), &[torrent("a", State::Downloading, 0)]);

    let broke = watch.observe(at(1), &[torrent("a", State::MissingFiles, 0)]);
    let still = watch.observe(at(2), &[torrent("a", State::MissingFiles, 0)]);
    watch.observe(at(3), &[torrent("a", State::Downloading, 0)]);
    let again = watch.observe(at(4), &[torrent("a", State::Error, 0)]);

    assert_eq!(
        broke,
        [Alert::Errored {
            hash: "a".into(),
            name: "name of a".into(),
            missing_files: true
        }]
    );
    assert_eq!(still, []);
    assert_eq!(
        again,
        [Alert::Errored {
            hash: "a".into(),
            name: "name of a".into(),
            missing_files: false
        }]
    );
}

#[test]
fn a_new_torrent_that_arrives_complete_is_not_news() {
    let mut watch = watch();
    watch.observe(at(0), &[]);

    assert_eq!(
        watch.observe(at(1), &[torrent("seeded", State::StalledUp, 0)]),
        []
    );
}

#[test]
fn engine_restart_does_not_replay_finished() {
    let mut watch = watch();
    watch.observe(at(0), &[torrent("a", State::Downloading, 0)]);
    watch.reset_baseline();

    let after_restart = watch.observe(at(5), &[torrent("a", State::StalledUp, 10)]);
    let next = watch.observe(at(6), &[torrent("a", State::StalledUp, 10)]);

    assert_eq!(after_restart, []);
    assert_eq!(next, []);
}
