//! What seedfast keeps beside the engine: categories, tags, history and
//! magnets still waiting for their metadata. One JSON file, keyed by the
//! lowercase hex info-hash, replaced whole on each save.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Store {
    /// By path, `Games/Switch` beside `Games`.
    pub categories: BTreeMap<String, Category>,
    pub entries: BTreeMap<String, Entry>,
    /// Tags that exist on their own, whether or not a torrent has them.
    pub tags: BTreeSet<String>,
    pub pending: BTreeMap<String, Pending>,
    /// Torrents taken out of the engine for a move or a recheck, until they
    /// are back in. A crash in between leaves the record to re-add from.
    pub recovering: BTreeMap<String, Recovery>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Category {
    /// Where its torrents go; `None` inherits the parent's, then the default.
    pub folder: Option<PathBuf>,
}

/// One torrent the engine holds.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Entry {
    pub category: String,
    pub tags: BTreeSet<String>,
    pub added_on: Timestamp,
    pub completed_on: Option<Timestamp>,
    pub seeding_seconds: u64,
    /// Totals from before the engine's current counters started (a move,
    /// a recheck, an import); the engine's counters add to these.
    pub uploaded_base: u64,
    pub downloaded_base: u64,
    /// The running counters as of the last save. A clean stop folds them
    /// into the totals; after a kill the next start does.
    pub uploaded_live: u64,
    pub downloaded_live: u64,
    /// The user moved it, so a category change leaves its files alone.
    pub moved_by_hand: bool,
    /// When it last sent or received data; `None` is never.
    pub last_activity: Option<Timestamp>,
}

/// A magnet whose metadata is still on its way. It stays out of the engine
/// until the metadata arrives.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Pending {
    pub magnet: String,
    pub category: String,
    pub tags: BTreeSet<String>,
    pub save_path: Option<PathBuf>,
    pub only_files: Option<Vec<usize>>,
    /// Added stopped once the metadata arrives.
    pub stopped: bool,
    pub added_on: Timestamp,
    /// The `[adding]` settings do not apply (an import).
    pub as_is: bool,
}

/// What re-adds a torrent that left the engine mid-move.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Recovery {
    /// The `.torrent` bytes, hex.
    pub torrent: String,
    /// librqbit's output folder.
    pub output: PathBuf,
    pub category: String,
    pub tags: BTreeSet<String>,
    pub only_files: Option<Vec<usize>>,
    pub stopped: bool,
    pub added_on: Timestamp,
    /// Every tracker it had, the ones its `.torrent` does not name included.
    pub trackers: Vec<String>,
}

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("Can't read or write {path}: {detail}")]
    Io { path: String, detail: String },
    #[error("{path} is damaged: {detail}")]
    Damaged { path: String, detail: String },
}

impl StoreError {
    fn io(path: &Path, err: &impl std::fmt::Display) -> Self {
        Self::Io {
            path: path.display().to_string(),
            detail: err.to_string(),
        }
    }
}

impl Store {
    /// A missing file is an empty store. A file that cannot be read is an
    /// error, so the caller never saves an empty store over it.
    ///
    /// # Errors
    /// The file exists but cannot be read or parsed.
    pub fn load(path: &Path) -> Result<Self, StoreError> {
        match std::fs::read(path) {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(|err| StoreError::Damaged {
                path: path.display().to_string(),
                detail: err.to_string(),
            }),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(err) => Err(StoreError::io(path, &err)),
        }
    }

    /// # Errors
    /// The folder or the file cannot be written.
    pub fn save(&self, path: &Path) -> Result<(), StoreError> {
        let json = serde_json::to_vec_pretty(self).map_err(|err| StoreError::io(path, &err))?;
        fastframe_file::write(path, json).map_err(|err| StoreError::io(path, &err))
    }

    /// The folder of `category` or of its nearest ancestor that names one,
    /// else `default`.
    #[must_use]
    pub fn folder_for(&self, category: &str, default: &Path) -> PathBuf {
        let mut path = category;
        while !path.is_empty() {
            if let Some(folder) = self.categories.get(path).and_then(|c| c.folder.as_ref()) {
                return folder.clone();
            }
            path = path.rsplit_once('/').map_or("", |(parent, _)| parent);
        }
        default.to_path_buf()
    }

    /// Renames `from` and every category below it so that `from` becomes
    /// `to`, in the categories and in the torrents that use them. `from`
    /// may exist only as the parent of another category. False, with
    /// nothing changed, when nothing is named `from` or below it, `to` is
    /// taken or `to` lies inside `from`.
    pub fn rename_category(&mut self, from: &str, to: &str) -> bool {
        let renamed = |category: &str| -> Option<String> {
            let rest = category.strip_prefix(from)?;
            (rest.is_empty() || rest.starts_with('/')).then(|| format!("{to}{rest}"))
        };
        let known = self.categories.keys().any(|name| renamed(name).is_some())
            || self
                .entries
                .values()
                .any(|entry| renamed(&entry.category).is_some());
        if !known || self.categories.contains_key(to) || renamed(to).is_some() {
            return false;
        }
        self.categories = std::mem::take(&mut self.categories)
            .into_iter()
            .map(|(name, category)| (renamed(&name).unwrap_or(name), category))
            .collect();
        for entry in self.entries.values_mut() {
            if let Some(name) = renamed(&entry.category) {
                entry.category = name;
            }
        }
        for pending in self.pending.values_mut() {
            if let Some(name) = renamed(&pending.category) {
                pending.category = name;
            }
        }
        true
    }

    /// The entry for `hash`, created uncategorised and added `now` when the
    /// engine holds a torrent the store never heard of.
    pub fn entry_or_default(&mut self, hash: &str, now: Timestamp) -> &mut Entry {
        self.entries
            .entry(hash.to_owned())
            .or_insert_with(|| Entry {
                added_on: now,
                ..Entry::default()
            })
    }

    /// Adds the running counters saved before a kill into the totals.
    pub fn fold_checkpoints(&mut self) {
        for entry in self.entries.values_mut() {
            entry.uploaded_base += std::mem::take(&mut entry.uploaded_live);
            entry.downloaded_base += std::mem::take(&mut entry.downloaded_live);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(seconds: i64) -> Timestamp {
        Timestamp::from_second(seconds).unwrap()
    }

    #[test]
    fn round_trips() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("data/store.json");
        let mut store = Store::default();
        store.categories.insert(
            "Games".into(),
            Category {
                folder: Some("/srv/games".into()),
            },
        );
        store.entries.insert(
            "ab".repeat(20),
            Entry {
                category: "Games".into(),
                tags: BTreeSet::from(["library".to_owned()]),
                added_on: at(1_700_000_000),
                completed_on: Some(at(1_700_000_100)),
                seeding_seconds: 42,
                uploaded_base: 7,
                downloaded_base: 9,
                uploaded_live: 3,
                downloaded_live: 4,
                moved_by_hand: true,
                last_activity: Some(at(1_700_000_300)),
            },
        );
        store.pending.insert(
            "cd".repeat(20),
            Pending {
                magnet: "magnet:?xt=urn:btih:cdcd".into(),
                only_files: Some(vec![0, 2]),
                added_on: at(1_700_000_200),
                ..Pending::default()
            },
        );

        store.save(&path).unwrap();

        assert_eq!(Store::load(&path).unwrap(), store);
    }

    #[test]
    fn corrupt_file_is_an_error_not_an_empty_store() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("store.json");
        std::fs::write(&path, b"{\"entries\": {").unwrap();

        assert!(matches!(
            Store::load(&path),
            Err(StoreError::Damaged { .. })
        ));
        assert_eq!(
            Store::load(&dir.path().join("none.json")).unwrap(),
            Store::default()
        );
    }

    #[test]
    fn renaming_a_category_takes_its_children_and_torrents_along() {
        let mut store = Store::default();
        for name in ["Games", "ROMs", "ROMs/PSP", "ROMsExtra"] {
            store.categories.insert(name.into(), Category::default());
        }
        store.entries.insert(
            "aa".into(),
            Entry {
                category: "ROMs/PSP".into(),
                ..Entry::default()
            },
        );

        assert!(store.rename_category("ROMs", "Games/ROMs"));

        let names: Vec<&str> = store.categories.keys().map(String::as_str).collect();
        assert_eq!(
            names,
            ["Games", "Games/ROMs", "Games/ROMs/PSP", "ROMsExtra"]
        );
        assert_eq!(store.entries["aa"].category, "Games/ROMs/PSP");
    }

    #[test]
    fn a_category_cannot_move_into_itself_or_onto_a_taken_name() {
        let mut store = Store::default();
        for name in ["Games", "Games/PC", "PC"] {
            store.categories.insert(name.into(), Category::default());
        }
        let before = store.clone();

        assert!(!store.rename_category("Games", "Games/PC/Games"));
        assert!(!store.rename_category("PC", "Games/PC"));
        assert!(!store.rename_category("Missing", "Other"));
        assert_eq!(store, before);
    }

    #[test]
    fn nested_category_inherits_the_parent_folder() {
        let mut store = Store::default();
        store.categories.insert(
            "Games".into(),
            Category {
                folder: Some("/srv/games".into()),
            },
        );
        store
            .categories
            .insert("Games/Switch".into(), Category::default());
        store.categories.insert(
            "Games/ROMs/PSP".into(),
            Category {
                folder: Some("/srv/psp".into()),
            },
        );
        let default = Path::new("/home/ada/Downloads");

        assert_eq!(
            store.folder_for("Games/Switch", default),
            Path::new("/srv/games")
        );
        assert_eq!(
            store.folder_for("Games/ROMs/PSX", default),
            Path::new("/srv/games")
        );
        assert_eq!(
            store.folder_for("Games/ROMs/PSP", default),
            Path::new("/srv/psp")
        );
        assert_eq!(store.folder_for("Movies", default), default);
        assert_eq!(store.folder_for("", default), default);
    }

    #[test]
    fn missing_entry_defaults_to_uncategorised_added_now() {
        let mut store = Store::default();
        let hash = "ef".repeat(20);

        let entry = store.entry_or_default(&hash, at(1_700_000_000));
        assert_eq!(entry.category, "");
        assert_eq!(entry.added_on, at(1_700_000_000));
        entry.category = "Movies".into();

        let again = store.entry_or_default(&hash, at(1_800_000_000));
        assert_eq!(again.category, "Movies");
        assert_eq!(again.added_on, at(1_700_000_000));
    }
}
