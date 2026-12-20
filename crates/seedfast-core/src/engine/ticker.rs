//! What librqbit does not keep: seeding time, when a torrent finished, and
//! the seeding goals. [`account`] decides from one snapshot; [`Ticker`]
//! applies it once a second.

use std::collections::HashSet;
use std::time::Duration;

use jiff::Timestamp;

use super::{Engine, EngineError};
use crate::config::Goals;
use crate::model::{State, Torrent};

/// The store is written at most this often by the ticker.
const SAVE_EVERY: Duration = Duration::from_secs(30);

/// What one tick changes.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Changes {
    /// Seconds to add to each torrent's seeding time.
    pub seeded: Vec<(String, u64)>,
    /// Torrents that finished for the first time.
    pub completed: Vec<String>,
    /// Torrents a goal stops.
    pub stop: Vec<String>,
    /// Torrents sending or receiving data right now.
    pub active: Vec<String>,
}

fn is_seeding(state: State) -> bool {
    matches!(state, State::Uploading | State::StalledUp | State::ForcedUp)
}

#[expect(clippy::cast_precision_loss, reason = "minutes against a goal")]
fn minutes(seconds: u64) -> f64 {
    seconds as f64 / 60.0
}

/// `elapsed` seconds passed since the last tick; `stopped` holds the
/// torrents a goal already stopped, which are never stopped again.
#[must_use]
pub fn account(
    torrents: &[Torrent],
    elapsed: u64,
    goals: &Goals,
    stopped: &HashSet<String, impl std::hash::BuildHasher>,
) -> Changes {
    let mut changes = Changes::default();
    for torrent in torrents {
        if torrent.state.is_complete() && torrent.completion_on.is_none() {
            changes.completed.push(torrent.hash.clone());
        }
        if torrent.dlspeed > 0 || torrent.upspeed > 0 {
            changes.active.push(torrent.hash.clone());
        }
        if !is_seeding(torrent.state) {
            continue;
        }
        changes.seeded.push((torrent.hash.clone(), elapsed));
        let seeded = torrent.seeding_time + elapsed;
        let ratio_met = goals.ratio.is_some_and(|goal| torrent.ratio >= goal);
        let time_met = goals
            .seeding_minutes
            .is_some_and(|goal| minutes(seeded) >= f64::from(goal));
        if (ratio_met || time_met) && !stopped.contains(&torrent.hash) {
            changes.stop.push(torrent.hash.clone());
        }
    }
    changes
}

/// The once-a-second bookkeeping of one engine.
#[derive(Debug, Default)]
pub struct Ticker {
    stopped: HashSet<String>,
    last_tick: Option<Timestamp>,
    last_save: Option<Timestamp>,
}

impl Ticker {
    /// Applies one tick and returns the torrents a goal stopped.
    ///
    /// # Errors
    /// Stopping a torrent or saving the store fails.
    pub async fn tick(
        &mut self,
        engine: &Engine,
        now: Timestamp,
        goals: &Goals,
    ) -> Result<Vec<String>, EngineError> {
        let elapsed = self.last_tick.map_or(0, |last| {
            u64::try_from(now.duration_since(last).as_secs()).unwrap_or_default()
        });
        self.last_tick = Some(now);
        let torrents = engine.snapshot().torrents;
        let changes = account(&torrents, elapsed, goals, &self.stopped);
        {
            let mut store = engine.store();
            for (hash, seconds) in &changes.seeded {
                store.entry_or_default(hash, now).seeding_seconds += seconds;
            }
            for hash in &changes.completed {
                store.entry_or_default(hash, now).completed_on = Some(now);
            }
            for hash in &changes.active {
                store.entry_or_default(hash, now).last_activity = Some(now);
            }
        }
        if !changes.stop.is_empty() {
            engine.stop_torrents(&changes.stop).await?;
            self.stopped.extend(changes.stop.iter().cloned());
        }
        let due = self
            .last_save
            .is_none_or(|last| now.duration_since(last).unsigned_abs() >= SAVE_EVERY);
        if due {
            engine.checkpoint_counters();
            engine.save()?;
            self.last_save = Some(now);
        }
        Ok(changes.stop)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn torrent(hash: &str, state: State, ratio: f64, seeding_time: u64) -> Torrent {
        Torrent {
            hash: hash.into(),
            state,
            ratio,
            seeding_time,
            completion_on: Some(Timestamp::UNIX_EPOCH),
            ..Torrent::default()
        }
    }

    #[test]
    fn seeding_time_counts_only_while_seeding() {
        let list = [
            torrent("a", State::Uploading, 0.0, 0),
            torrent("b", State::StalledUp, 0.0, 0),
            torrent("c", State::StoppedUp, 0.0, 0),
            torrent("d", State::Downloading, 0.0, 0),
        ];

        let changes = account(&list, 5, &Goals::default(), &HashSet::new());

        assert_eq!(changes.seeded, [("a".into(), 5), ("b".into(), 5)]);
        assert!(changes.stop.is_empty());
    }

    #[test]
    fn activity_is_stamped_only_while_data_moves() {
        let mut downloading = torrent("down", State::Downloading, 0.0, 0);
        downloading.dlspeed = 10;
        let mut uploading = torrent("up", State::Uploading, 0.0, 0);
        uploading.upspeed = 1;
        let list = [
            downloading,
            torrent("idle", State::StalledUp, 0.0, 0),
            uploading,
        ];

        let changes = account(&list, 1, &Goals::default(), &HashSet::new());

        assert_eq!(changes.active, ["down", "up"]);
    }

    #[test]
    fn ratio_goal_uses_the_all_time_ratio() {
        let goals = Goals {
            ratio: Some(1.0),
            seeding_minutes: None,
        };
        let list = [
            torrent("under", State::Uploading, 0.99, 0),
            torrent("over", State::Uploading, 1.0, 0),
        ];

        let changes = account(&list, 1, &goals, &HashSet::new());

        assert_eq!(changes.stop, ["over"]);
    }

    #[test]
    fn goal_reached_stops_once() {
        let goals = Goals {
            ratio: None,
            seeding_minutes: Some(10),
        };
        let list = [torrent("a", State::Uploading, 0.0, 599)];

        let first = account(&list, 1, &goals, &HashSet::new());
        let again = account(&list, 1, &goals, &HashSet::from(["a".to_owned()]));

        assert_eq!(first.stop, ["a"]);
        assert!(again.stop.is_empty());
    }

    #[test]
    fn completed_on_set_on_first_finish_only() {
        let mut fresh = torrent("new", State::StalledUp, 0.0, 0);
        fresh.completion_on = None;
        let mut downloading = torrent("dl", State::Downloading, 0.0, 0);
        downloading.completion_on = None;
        let list = [fresh, downloading, torrent("old", State::StoppedUp, 0.0, 0)];

        let changes = account(&list, 1, &Goals::default(), &HashSet::new());

        assert_eq!(changes.completed, ["new"]);
    }
}
