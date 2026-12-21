//! How much room a disk has left.

use std::path::Path;

/// Bytes an unprivileged user can still write on the disk that holds `path`.
/// A folder that does not exist yet answers for its nearest ancestor that
/// does. `None` when no ancestor can be asked, as with a relative path.
#[must_use]
pub fn free_space(path: &Path) -> Option<u64> {
    path.ancestors()
        .find_map(|dir| rustix::fs::statvfs(dir).ok())
        .map(|disk| disk.f_bavail.saturating_mul(disk.f_frsize))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_that_exists_says_how_much_room_its_disk_has() {
        let dir = tempfile::tempdir().unwrap();

        assert!(free_space(dir.path()).is_some_and(|free| free > 0));
    }

    #[test]
    fn a_folder_not_made_yet_answers_for_its_nearest_parent() {
        let dir = tempfile::tempdir().unwrap();

        let free = free_space(&dir.path().join("Shows/Severance/Season 2"));

        assert!(free.is_some_and(|free| free > 0));
    }

    #[test]
    fn a_path_with_nothing_to_ask_has_no_answer() {
        assert_eq!(free_space(Path::new("")), None);
    }
}
