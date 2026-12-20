//! Moving a torrent's files and checking them again. librqbit can do
//! neither on a torrent it holds, so both take the torrent out (files kept)
//! and add it back from its own `.torrent`, keeping the store entry.

use std::path::{Path, PathBuf};

use librqbit::api::TorrentIdOrHash;

use super::add::{AddSource, Placing};
use super::{Engine, EngineError, id_of, placement, tracker_urls};
use crate::store::Recovery;

impl Engine {
    /// Moves the torrent's files under `to`, which becomes its save path.
    ///
    /// # Errors
    /// The hash is unknown, the files cannot be moved, or librqbit refuses.
    pub async fn relocate(&self, hash: &str, to: PathBuf) -> Result<(), EngineError> {
        self.readd(hash, Some(to)).await
    }

    /// Checks every piece on disk again.
    ///
    /// # Errors
    /// The hash is unknown, or librqbit refuses.
    pub async fn recheck(&self, hash: &str) -> Result<(), EngineError> {
        self.readd(hash, None).await
    }

    async fn readd(&self, hash: &str, to: Option<PathBuf>) -> Result<(), EngineError> {
        let handle = self.handle(hash)?;
        let torrent = handle
            .metadata
            .load_full()
            .map(|metadata| metadata.torrent_bytes.to_vec())
            .ok_or_else(|| EngineError::Invalid("The metadata is still on its way.".to_owned()))?;
        let stopped = handle.is_paused();
        let only_files = handle.only_files();
        let trackers = tracker_urls(&handle);
        let output = handle.output_folder().to_path_buf();
        let place = placement(&handle);
        let own_folder = output != place.save_path;
        self.fold_counters(&handle);
        if !stopped {
            self.inner
                .session
                .pause(&handle)
                .await
                .map_err(|err| EngineError::engine(&err))?;
        }
        let id = handle.info_hash();
        drop(handle);
        let moved = match &to {
            Some(to) => {
                let target = to.join(
                    place
                        .content_path
                        .file_name()
                        .map_or_else(|| Path::new(""), Path::new),
                );
                move_content(&place.content_path, &target).map(|()| {
                    let output = if own_folder {
                        target.clone()
                    } else {
                        to.clone()
                    };
                    (output, Some(target))
                })
            }
            None => Ok((output, None)),
        };
        let (new_output, moved_to) = match moved {
            Ok(moved) => moved,
            Err(err) => {
                self.resume(hash, stopped).await;
                return Err(err);
            }
        };
        let was_by_hand;
        let placing = {
            let mut store = self.store();
            let entry = store.entry_or_default(hash, jiff::Timestamp::now());
            was_by_hand = entry.moved_by_hand;
            if to.is_some() {
                entry.moved_by_hand = true;
            }
            Placing {
                category: entry.category.clone(),
                tags: entry.tags.clone(),
                save_path: None,
                only_files,
                stopped,
                added_on: entry.added_on,
                trackers: trackers.clone(),
                as_is: true,
            }
        };
        let record = Recovery {
            torrent: hex::encode(&torrent),
            output: new_output.clone(),
            category: placing.category.clone(),
            tags: placing.tags.clone(),
            only_files: placing.only_files.clone(),
            stopped,
            added_on: placing.added_on,
            trackers,
        };
        if let Err(err) = self.swap_out(hash, id, record).await {
            if let Some(target) = &moved_to
                && let Err(back) = move_content(target, &place.content_path)
            {
                log::warn!("{hash}: moving the files back failed: {back}");
            }
            {
                let mut store = self.store();
                store.recovering.remove(hash);
                store
                    .entry_or_default(hash, jiff::Timestamp::now())
                    .moved_by_hand = was_by_hand;
            }
            self.resume(hash, stopped).await;
            return Err(err);
        }
        self.add_at(hash, &AddSource::Bytes(torrent), new_output, placing, &[])
            .await
    }

    /// Records how to re-add the torrent, then takes it out of the engine
    /// with its files kept.
    async fn swap_out(
        &self,
        hash: &str,
        id: librqbit::dht::Id20,
        record: Recovery,
    ) -> Result<(), EngineError> {
        self.store().recovering.insert(hash.to_owned(), record);
        self.save()?;
        if let Err(err) = self
            .inner
            .session
            .delete(TorrentIdOrHash::Hash(id), false)
            .await
        {
            if self.inner.session.get(TorrentIdOrHash::Hash(id)).is_some() {
                return Err(EngineError::engine(&err));
            }
            log::warn!("{hash} removed with an error: {err:#}");
        }
        Ok(())
    }

    async fn resume(&self, hash: &str, stopped: bool) {
        if stopped {
            return;
        }
        let Ok(handle) = self.handle(hash) else {
            return;
        };
        if let Err(err) = self.inner.session.unpause(&handle).await {
            log::warn!("{hash} could not be started again: {err:#}");
        }
    }

    /// Re-adds the torrents a crash took out of the engine mid-move. One
    /// that cannot come back stays recorded for the next start.
    pub(super) async fn recover(&self) {
        let records: Vec<(String, Recovery)> = self
            .store()
            .recovering
            .iter()
            .map(|(hash, record)| (hash.clone(), record.clone()))
            .collect();
        for (hash, record) in records {
            if let Err(err) = self.recover_one(&hash, record).await {
                log::warn!("{hash} could not be recovered: {err}");
            }
        }
    }

    async fn recover_one(&self, hash: &str, record: Recovery) -> Result<(), EngineError> {
        let torrent = hex::decode(&record.torrent)
            .map_err(|err| EngineError::Invalid(format!("The recovery record: {err}")))?;
        if self.lookup_held(hash) {
            let id = id_of(hash)?;
            self.inner
                .session
                .delete(TorrentIdOrHash::Hash(id), false)
                .await
                .map_err(|err| EngineError::engine(&err))?;
        }
        let placing = Placing {
            category: record.category,
            tags: record.tags,
            save_path: None,
            only_files: record.only_files,
            stopped: record.stopped,
            added_on: record.added_on,
            trackers: record.trackers,
            as_is: true,
        };
        self.add_at(
            hash,
            &AddSource::Bytes(torrent),
            record.output,
            placing,
            &[],
        )
        .await
    }
}

/// Renames `from` to `to`, copying and removing when they are on different
/// disks. A missing `from` is nothing to move.
fn move_content(from: &Path, to: &Path) -> Result<(), EngineError> {
    let fail = |err: std::io::Error| EngineError::Move(format!("{}: {err}", from.display()));
    if !from.exists() || from == to {
        return Ok(());
    }
    if let Some(parent) = to.parent() {
        std::fs::create_dir_all(parent).map_err(fail)?;
    }
    match std::fs::rename(from, to) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == std::io::ErrorKind::CrossesDevices => {
            copy_all(from, to).map_err(fail)?;
            if from.is_dir() {
                std::fs::remove_dir_all(from).map_err(fail)
            } else {
                std::fs::remove_file(from).map_err(fail)
            }
        }
        Err(err) => Err(fail(err)),
    }
}

fn copy_all(from: &Path, to: &Path) -> std::io::Result<()> {
    if from.is_dir() {
        std::fs::create_dir_all(to)?;
        for item in std::fs::read_dir(from)? {
            let item = item?;
            copy_all(&item.path(), &to.join(item.file_name()))?;
        }
        Ok(())
    } else {
        std::fs::copy(from, to).map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn moves_a_folder_and_creates_the_parent() {
        let dir = tempfile::tempdir().unwrap();
        let from = dir.path().join("a/album");
        std::fs::create_dir_all(&from).unwrap();
        std::fs::write(from.join("one.flac"), b"1").unwrap();
        let to = dir.path().join("b/c/album");

        move_content(&from, &to).unwrap();

        assert!(!from.exists());
        assert_eq!(std::fs::read(to.join("one.flac")).unwrap(), b"1");
    }

    #[test]
    fn copy_all_keeps_the_tree() {
        let dir = tempfile::tempdir().unwrap();
        let from = dir.path().join("src");
        std::fs::create_dir_all(from.join("sub")).unwrap();
        std::fs::write(from.join("sub/x"), b"x").unwrap();
        let to = dir.path().join("dst");

        copy_all(&from, &to).unwrap();

        assert_eq!(std::fs::read(to.join("sub/x")).unwrap(), b"x");
    }
}
