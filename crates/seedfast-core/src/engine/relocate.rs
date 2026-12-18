//! Moving a torrent's files and checking them again. librqbit can do
//! neither on a torrent it holds, so both take the torrent out (files kept)
//! and add it back from its own `.torrent`, keeping the store entry.

use std::path::{Path, PathBuf};

use librqbit::api::TorrentIdOrHash;

use super::add::{AddSource, Placing};
use super::{Engine, EngineError, placement};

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
        let new_output = match &to {
            Some(to) => {
                let target = to.join(
                    place
                        .content_path
                        .file_name()
                        .map_or_else(|| Path::new(""), Path::new),
                );
                move_content(&place.content_path, &target)?;
                if own_folder { target } else { to.clone() }
            }
            None => output,
        };
        let id = handle.info_hash();
        drop(handle);
        self.inner
            .session
            .delete(TorrentIdOrHash::Hash(id), false)
            .await
            .map_err(|err| EngineError::engine(&err))?;
        let (category, tags, added_on) = {
            let mut store = self.store();
            let entry = store.entry_or_default(hash, jiff::Timestamp::now());
            if to.is_some() {
                entry.moved_by_hand = true;
            }
            (entry.category.clone(), entry.tags.clone(), entry.added_on)
        };
        let placing = Placing {
            category,
            tags,
            save_path: None,
            only_files,
            stopped,
            added_on,
        };
        self.add_at(hash, &AddSource::Bytes(torrent), new_output, placing, &[])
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
