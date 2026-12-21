//! File storage that leaves a file of the right length alone.
//!
//! librqbit sets the length of every file after each check, at add and at
//! every start. On Linux that changes the modification time even when the
//! length is already right, so a library would look rewritten to a media
//! server or a backup each time the app opens.

use std::any::TypeId;
use std::io::IoSlice;
use std::path::Path;

use librqbit::storage::filesystem::FilesystemStorageFactory;
use librqbit::storage::{BoxStorageFactory, StorageFactory, StorageFactoryExt, TorrentStorage};
use librqbit::{ManagedTorrentShared, TorrentMetadata};
use librqbit_core::lengths::ValidPieceIndex;

#[derive(Default, Clone, Copy)]
pub(super) struct Factory(FilesystemStorageFactory);

impl StorageFactory for Factory {
    type Storage = Storage;

    fn create(
        &self,
        shared: &ManagedTorrentShared,
        metadata: &TorrentMetadata,
    ) -> anyhow::Result<Storage> {
        Ok(Storage(Box::new(self.0.create(shared, metadata)?)))
    }

    /// Session persistence only saves torrents whose factory says it is the
    /// filesystem one.
    fn is_type_id(&self, type_id: TypeId) -> bool {
        self.0.is_type_id(type_id)
    }

    fn clone_box(&self) -> BoxStorageFactory {
        self.boxed()
    }
}

pub(super) struct Storage(Box<dyn TorrentStorage>);

impl Storage {
    /// The storage gives no path or length, so the end is found by reading:
    /// the last byte is there and the one after it is not.
    fn has_length(&self, file_id: usize, length: u64) -> bool {
        let mut byte = [0u8];
        let reaches = length == 0 || self.0.pread_exact(file_id, length - 1, &mut byte).is_ok();
        reaches && self.0.pread_exact(file_id, length, &mut byte).is_err()
    }
}

impl TorrentStorage for Storage {
    fn init(
        &mut self,
        shared: &ManagedTorrentShared,
        metadata: &TorrentMetadata,
    ) -> anyhow::Result<()> {
        self.0.init(shared, metadata)
    }

    fn pread_exact(&self, file_id: usize, offset: u64, buf: &mut [u8]) -> anyhow::Result<()> {
        self.0.pread_exact(file_id, offset, buf)
    }

    fn pwrite_all(&self, file_id: usize, offset: u64, buf: &[u8]) -> anyhow::Result<()> {
        self.0.pwrite_all(file_id, offset, buf)
    }

    fn pwrite_all_vectored(
        &self,
        file_id: usize,
        offset: u64,
        bufs: [IoSlice<'_>; 2],
    ) -> anyhow::Result<usize> {
        self.0.pwrite_all_vectored(file_id, offset, bufs)
    }

    fn remove_file(&self, file_id: usize, filename: &Path) -> anyhow::Result<()> {
        self.0.remove_file(file_id, filename)
    }

    fn remove_directory_if_empty(&self, path: &Path) -> anyhow::Result<()> {
        self.0.remove_directory_if_empty(path)
    }

    fn ensure_file_length(&self, file_id: usize, length: u64) -> anyhow::Result<()> {
        if self.has_length(file_id, length) {
            return Ok(());
        }
        self.0.ensure_file_length(file_id, length)
    }

    fn take(&self) -> anyhow::Result<Box<dyn TorrentStorage>> {
        Ok(Box::new(Self(self.0.take()?)))
    }

    fn on_piece_completed(&self, piece_index: ValidPieceIndex) -> anyhow::Result<()> {
        self.0.on_piece_completed(piece_index)
    }
}
