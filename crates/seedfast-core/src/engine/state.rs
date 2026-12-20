//! librqbit's few states, mapped onto qBittorrent's, which the list, the
//! filters and the API all speak.

use librqbit::TorrentStatsState;

use crate::model::State;

/// One sample of a torrent in the engine.
#[derive(Debug, Clone, Copy)]
pub struct Sample<'a> {
    pub phase: &'a TorrentStatsState,
    /// Every selected piece is on disk.
    pub finished: bool,
    pub error: Option<&'a str>,
    pub down_bps: u64,
    pub up_bps: u64,
}

#[must_use]
pub fn derive(sample: Sample<'_>) -> State {
    let done = sample.finished;
    match sample.phase {
        TorrentStatsState::Initializing { .. } if done => State::CheckingUp,
        TorrentStatsState::Initializing { .. } => State::CheckingDl,
        TorrentStatsState::Paused if done => State::StoppedUp,
        TorrentStatsState::Paused => State::StoppedDl,
        TorrentStatsState::Error if sample.error.is_some_and(names_a_missing_file) => {
            State::MissingFiles
        }
        TorrentStatsState::Error => State::Error,
        TorrentStatsState::Live if done && sample.up_bps > 0 => State::Uploading,
        TorrentStatsState::Live if done => State::StalledUp,
        TorrentStatsState::Live if sample.down_bps > 0 => State::Downloading,
        TorrentStatsState::Live => State::StalledDl,
    }
}

fn names_a_missing_file(error: &str) -> bool {
    error.contains("No such file or directory") || error.contains("os error 2)")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(
        phase: TorrentStatsState,
        finished: bool,
        error: Option<&'static str>,
        down_bps: u64,
        up_bps: u64,
    ) -> State {
        derive(Sample {
            phase: &phase,
            finished,
            error,
            down_bps,
            up_bps,
        })
    }

    #[test]
    fn every_phase_maps_to_one_state() {
        let init = TorrentStatsState::Initializing { paused: false };
        let paused = TorrentStatsState::Paused;
        let live = TorrentStatsState::Live;
        let error = TorrentStatsState::Error;
        let rows = [
            (sample(init, false, None, 0, 0), State::CheckingDl),
            (sample(init, true, None, 0, 0), State::CheckingUp),
            (sample(paused, false, None, 0, 0), State::StoppedDl),
            (sample(paused, true, None, 0, 0), State::StoppedUp),
            (sample(live, false, None, 10, 0), State::Downloading),
            (sample(live, false, None, 0, 10), State::StalledDl),
            (sample(live, true, None, 0, 10), State::Uploading),
            (sample(live, true, None, 0, 0), State::StalledUp),
            (
                sample(error, false, Some("open: Permission denied"), 0, 0),
                State::Error,
            ),
            (
                sample(
                    error,
                    true,
                    Some("error opening \"a\": No such file or directory (os error 2)"),
                    0,
                    0,
                ),
                State::MissingFiles,
            ),
        ];
        for (row, (got, want)) in rows.into_iter().enumerate() {
            assert_eq!(got, want, "row {row}");
        }
    }
}
