//! Which torrent changes deserve a notification. A pure state machine: the
//! caller passes the clock and the torrents, nothing here reads either.

use std::collections::HashMap;
use std::time::Duration;

use jiff::{SignedDuration, Timestamp};

use crate::model::{State, Torrent};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Alert {
    Finished {
        hash: String,
        name: String,
    },
    /// No progress for `minutes` while the engine was trying to download.
    Stalled {
        hash: String,
        name: String,
        minutes: u32,
    },
    Errored {
        hash: String,
        name: String,
        missing_files: bool,
    },
}

#[derive(Debug, Clone)]
struct Seen {
    downloaded: u64,
    complete: bool,
    /// Since when the engine has tried to download it without progress;
    /// `None` while it is not trying (stopped, queued, complete).
    waiting_since: Option<Timestamp>,
    stall_told: bool,
    error_told: bool,
}

#[derive(Debug, Clone)]
pub struct Watch {
    stall_after: SignedDuration,
    seen: HashMap<String, Seen>,
    baseline: bool,
}

impl Watch {
    #[must_use]
    pub fn new(stall_after: Duration) -> Self {
        Self {
            stall_after: SignedDuration::try_from(stall_after).unwrap_or(SignedDuration::MAX),
            seen: HashMap::new(),
            baseline: false,
        }
    }

    /// The next observation only records, as after [`Watch::new`]: for a new
    /// connection or an engine restart, whose state is not news.
    pub fn reset_baseline(&mut self) {
        self.seen.clear();
        self.baseline = false;
    }

    pub fn observe(&mut self, now: Timestamp, torrents: &[Torrent]) -> Vec<Alert> {
        let quiet = !self.baseline;
        self.baseline = true;
        self.seen
            .retain(|hash, _| torrents.iter().any(|torrent| &torrent.hash == hash));
        let mut alerts = Vec::new();
        for torrent in torrents {
            let errored = matches!(torrent.state, State::Error | State::MissingFiles);
            let Some(seen) = self.seen.get_mut(&torrent.hash) else {
                let complete = complete(torrent, torrent.state.is_complete());
                self.seen.insert(
                    torrent.hash.clone(),
                    Seen {
                        downloaded: torrent.downloaded,
                        complete,
                        waiting_since: trying(torrent, complete).then_some(now),
                        stall_told: false,
                        error_told: errored,
                    },
                );
                if errored && !quiet {
                    alerts.push(errored_alert(torrent));
                }
                continue;
            };

            let complete = complete(torrent, seen.complete);
            if complete && !seen.complete {
                alerts.push(Alert::Finished {
                    hash: torrent.hash.clone(),
                    name: torrent.name.clone(),
                });
            }
            seen.complete = complete;

            if errored && !seen.error_told {
                alerts.push(errored_alert(torrent));
            }
            seen.error_told = errored;

            let since = match seen.waiting_since {
                Some(since) if torrent.downloaded <= seen.downloaded => since,
                _ => {
                    seen.stall_told = false;
                    now
                }
            };
            seen.waiting_since = trying(torrent, complete).then_some(since);
            seen.downloaded = torrent.downloaded;
            let waited = now.duration_since(since);
            if seen.waiting_since.is_some() && !seen.stall_told && waited >= self.stall_after {
                seen.stall_told = true;
                alerts.push(Alert::Stalled {
                    hash: torrent.hash.clone(),
                    name: torrent.name.clone(),
                    minutes: u32::try_from(waited.as_secs() / 60).unwrap_or(u32::MAX),
                });
            }
        }
        alerts
    }
}

fn trying(torrent: &Torrent, complete: bool) -> bool {
    torrent.state.is_active_download() && !complete
}

/// Every wanted piece is on disk. While the engine checks or moves the data
/// its progress means something else, so the last answer stands.
fn complete(torrent: &Torrent, before: bool) -> bool {
    match torrent.state {
        State::CheckingUp
        | State::CheckingDl
        | State::CheckingResumeData
        | State::Moving
        | State::Allocating => before,
        _ => torrent.progress >= 1.0,
    }
}

fn errored_alert(torrent: &Torrent) -> Alert {
    Alert::Errored {
        hash: torrent.hash.clone(),
        name: torrent.name.clone(),
        missing_files: torrent.state == State::MissingFiles,
    }
}
