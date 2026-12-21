//! Bringing torrents over from qBittorrent: [`detect`] finds its profile,
//! [`scan`] reads the `BT_backup` folder, [`read_categories`] reads the
//! categories file, and [`Engine::import`] adds what they found with the
//! category, tags and counters qBittorrent kept.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use jiff::Timestamp;

use crate::engine::{AddRequest, AddSource, Engine, EngineError, magnet_uri};
use crate::magnet::info_hash_of_magnet;
use crate::torrent_file::{Value, decode, info_hash_of_file};

/// One torrent qBittorrent held.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Imported {
    /// Lowercase 40-hex id, the one the engine will know it by.
    pub hash: String,
    pub name: Option<String>,
    /// The `.torrent` file, or a magnet when qBittorrent had no file for it.
    pub source: AddSource,
    /// Where qBittorrent kept the content (the folder holding it); `None`
    /// leaves the choice to the category's folder.
    pub save_path: Option<PathBuf>,
    pub category: String,
    pub tags: BTreeSet<String>,
    pub added_on: Option<Timestamp>,
    pub completed_on: Option<Timestamp>,
    pub uploaded: u64,
    pub downloaded: u64,
    pub seeding_seconds: u64,
    pub stopped: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ImportReport {
    pub added: Vec<String>,
    pub skipped_known: Vec<String>,
    /// Hash and the reason it was left out.
    pub failed: Vec<(String, String)>,
    pub categories_added: usize,
}

#[derive(Debug, thiserror::Error)]
pub enum ImportError {
    #[error("Can't read {path}: {detail}")]
    Io { path: String, detail: String },
}

impl ImportError {
    fn io(path: &Path, err: &dyn std::fmt::Display) -> Self {
        Self::Io {
            path: path.display().to_string(),
            detail: err.to_string(),
        }
    }
}

/// A qBittorrent profile that can be imported.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Source {
    pub bt_backup: PathBuf,
    /// How many `.fastresume` files the folder holds.
    pub torrents: usize,
    /// `None` when the folder is not inside a qBittorrent profile, or the
    /// profile has no categories file.
    pub categories_file: Option<PathBuf>,
    pub categories: usize,
    /// qBittorrent's `lockfile` is there, so it is probably open and still
    /// writing to the folder.
    pub running: bool,
}

impl Source {
    /// `None` when the folder holds no `.fastresume` file.
    #[must_use]
    pub fn at(bt_backup: &Path) -> Option<Self> {
        let torrents = std::fs::read_dir(bt_backup)
            .ok()?
            .filter_map(Result::ok)
            .filter(|entry| {
                Path::new(&entry.file_name())
                    .extension()
                    .is_some_and(|ext| ext == "fastresume")
            })
            .count();
        if torrents == 0 {
            return None;
        }
        let config = config_dir_of(bt_backup);
        let categories_file = config
            .as_ref()
            .map(|dir| dir.join("categories.json"))
            .filter(|file| file.is_file());
        let categories = categories_file
            .as_deref()
            .and_then(|file| read_categories(file).ok())
            .map_or(0, |found| found.len());
        Some(Self {
            bt_backup: bt_backup.to_owned(),
            torrents,
            categories_file,
            categories,
            running: config.is_some_and(|dir| dir.join("lockfile").exists()),
        })
    }
}

/// The system install first, then the Flatpak; the first one holding
/// torrents.
#[must_use]
pub fn detect(home: &Path) -> Option<Source> {
    [".local/share", ".var/app/org.qbittorrent.qBittorrent/data"]
        .iter()
        .find_map(|data| Source::at(&home.join(data).join("qBittorrent/BT_backup")))
}

/// The config folder that goes with a `BT_backup`: `~/.config/qBittorrent`
/// for `~/.local/share/qBittorrent`, `<app>/config/qBittorrent` for the
/// Flatpak's `<app>/data/qBittorrent`.
fn config_dir_of(bt_backup: &Path) -> Option<PathBuf> {
    let data = bt_backup
        .parent()
        .filter(|dir| dir.ends_with("qBittorrent"))?
        .parent()?;
    if data.ends_with(".local/share") {
        Some(data.parent()?.parent()?.join(".config/qBittorrent"))
    } else if data.ends_with("data") {
        Some(data.parent()?.join("config/qBittorrent"))
    } else {
        None
    }
}

#[derive(serde::Deserialize)]
struct CategoryEntry {
    #[serde(default)]
    save_path: Option<String>,
}

/// The categories of a `categories.json`, by name, each with its folder
/// when qBittorrent had one set.
///
/// # Errors
/// The file cannot be read or is not a categories file.
pub fn read_categories(file: &Path) -> Result<Vec<(String, Option<PathBuf>)>, ImportError> {
    let bytes = std::fs::read(file).map_err(|err| ImportError::io(file, &err))?;
    let entries: BTreeMap<String, CategoryEntry> =
        serde_json::from_slice(&bytes).map_err(|err| ImportError::io(file, &err))?;
    Ok(entries
        .into_iter()
        .map(|(name, entry)| {
            let folder = entry
                .save_path
                .filter(|path| !path.is_empty())
                .map(PathBuf::from);
            (name, folder)
        })
        .collect())
}

/// Reads every `<hash>.fastresume` of a `BT_backup` folder, with its
/// `<hash>.torrent` when there is a good one. A file that cannot be read
/// is logged and left out; the others still come back, by hash.
///
/// # Errors
/// The folder cannot be read.
pub fn scan(bt_backup: &Path) -> Result<Vec<Imported>, ImportError> {
    let mut items = Vec::new();
    for entry in std::fs::read_dir(bt_backup).map_err(|err| ImportError::io(bt_backup, &err))? {
        let path = entry
            .map_err(|err| ImportError::io(bt_backup, &err))?
            .path();
        if path.extension().is_none_or(|ext| ext != "fastresume") {
            continue;
        }
        match read_item(&path) {
            Ok(item) => items.push(item),
            Err(why) => log::warn!("import: {} left out: {why}", path.display()),
        }
    }
    items.sort_by(|a, b| a.hash.cmp(&b.hash));
    Ok(items)
}

fn read_item(path: &Path) -> Result<Imported, String> {
    let stem = path
        .file_stem()
        .and_then(std::ffi::OsStr::to_str)
        .map(str::to_ascii_lowercase)
        .filter(|stem| stem.len() == 40 && stem.bytes().all(|b| b.is_ascii_hexdigit()))
        .ok_or("the file name is not an info-hash")?;
    let bytes = std::fs::read(path).map_err(|err| err.to_string())?;
    let resume = decode(&bytes).map_err(|err| err.to_string())?;
    if !matches!(resume, Value::Dict(_)) {
        return Err("it is not a dictionary".to_owned());
    }
    let name = text(&resume, "qBt-name").map(str::to_owned);

    let torrent = std::fs::read(path.with_extension("torrent"))
        .ok()
        .and_then(|torrent| {
            let hash = info_hash_of_file(&torrent).ok()?;
            Some((hash, torrent))
        });
    let (hash, source) = if let Some((hash, torrent)) = torrent {
        (hash, AddSource::Bytes(torrent))
    } else {
        let magnet = magnet_for(&resume, &stem, name.as_deref());
        (stem, AddSource::Magnet(magnet))
    };

    Ok(Imported {
        hash,
        name,
        source,
        save_path: text(&resume, "qBt-savePath")
            .filter(|path| !path.is_empty())
            .or_else(|| text(&resume, "save_path").filter(|path| !path.is_empty()))
            .map(PathBuf::from),
        category: text(&resume, "qBt-category").unwrap_or_default().to_owned(),
        tags: resume
            .get("qBt-tags")
            .and_then(Value::as_list)
            .unwrap_or_default()
            .iter()
            .filter_map(Value::as_str)
            .filter(|tag| !tag.is_empty())
            .map(str::to_owned)
            .collect(),
        added_on: moment(&resume, "added_time"),
        completed_on: moment(&resume, "completed_time"),
        uploaded: count(&resume, "total_uploaded"),
        downloaded: count(&resume, "total_downloaded"),
        seeding_seconds: count(&resume, "seeding_time"),
        stopped: ["paused", "qBt-paused"]
            .iter()
            .any(|key| resume.get(key).and_then(Value::as_int).unwrap_or(0) != 0),
    })
}

/// qBittorrent's own link when it names this torrent, else one built from
/// the hash, the name and the trackers.
fn magnet_for(resume: &Value, hash: &str, name: Option<&str>) -> String {
    text(resume, "qBt-magnetUri")
        .filter(|uri| info_hash_of_magnet(uri).as_deref() == Some(hash))
        .map_or_else(
            || magnet_uri(hash, name.unwrap_or(hash), &trackers_of(resume)),
            str::to_owned,
        )
}

fn text<'a>(resume: &'a Value, key: &str) -> Option<&'a str> {
    resume.get(key).and_then(Value::as_str)
}

fn count(resume: &Value, key: &str) -> u64 {
    resume
        .get(key)
        .and_then(Value::as_int)
        .and_then(|value| u64::try_from(value).ok())
        .unwrap_or(0)
}

/// A time qBittorrent wrote as Unix seconds, where 0 or less means never.
fn moment(resume: &Value, key: &str) -> Option<Timestamp> {
    resume
        .get(key)
        .and_then(Value::as_int)
        .filter(|seconds| *seconds > 0)
        .and_then(|seconds| Timestamp::from_second(seconds).ok())
}

/// `trackers` holds tiers, each a list of URLs.
fn trackers_of(resume: &Value) -> Vec<String> {
    resume
        .get("trackers")
        .and_then(Value::as_list)
        .unwrap_or_default()
        .iter()
        .flat_map(|tier| match tier.as_list() {
            Some(urls) => urls.iter().filter_map(Value::as_str).collect(),
            None => tier.as_str().into_iter().collect::<Vec<_>>(),
        })
        .map(str::to_owned)
        .collect()
}

impl Engine {
    /// Adds each torrent where qBittorrent kept its files, so what is on
    /// disk is checked rather than downloaded again, and carries over its
    /// category, tags, history and transfer totals. One that fails is
    /// reported and the rest go on.
    ///
    /// `categories` that are missing are created first, with their folders;
    /// one that exists keeps the folder it has.
    pub async fn import(
        &self,
        items: Vec<Imported>,
        categories: Vec<(String, Option<PathBuf>)>,
    ) -> ImportReport {
        let mut report = ImportReport {
            categories_added: self.add_categories(categories),
            ..ImportReport::default()
        };
        for item in items {
            let hash = item.hash.clone();
            if self.lookup(&hash) {
                report.skipped_known.push(hash);
                continue;
            }
            match self.import_one(item).await {
                Ok(()) => report.added.push(hash),
                Err(EngineError::Exists(_)) => report.skipped_known.push(hash),
                Err(err) => report.failed.push((hash, err.to_string())),
            }
        }
        report
    }

    async fn import_one(&self, item: Imported) -> Result<(), EngineError> {
        let hash = self
            .add(AddRequest {
                category: item.category.clone(),
                tags: item.tags,
                save_path: item.save_path,
                stopped: item.stopped,
                as_is: true,
                ..AddRequest::new(item.source)
            })
            .await?;
        {
            let mut store = self.store();
            if !item.category.is_empty() {
                store.categories.entry(item.category).or_default();
            }
            let entry = store.entry_or_default(&hash, item.added_on.unwrap_or_else(Timestamp::now));
            if let Some(added_on) = item.added_on {
                entry.added_on = added_on;
            }
            entry.completed_on = item.completed_on;
            entry.seeding_seconds = item.seeding_seconds;
            entry.uploaded_base = item.uploaded;
            entry.downloaded_base = item.downloaded;
            if let (Some(pending), Some(added_on)) = (store.pending.get_mut(&hash), item.added_on) {
                pending.added_on = added_on;
            }
        }
        self.save()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn int(value: i64) -> Vec<u8> {
        format!("i{value}e").into_bytes()
    }

    fn string(value: &str) -> Vec<u8> {
        format!("{}:{value}", value.len()).into_bytes()
    }

    fn list(items: &[Vec<u8>]) -> Vec<u8> {
        let mut out = vec![b'l'];
        out.extend(items.concat());
        out.push(b'e');
        out
    }

    /// Keys must come sorted, as bencode wants.
    fn dict(entries: &[(&str, Vec<u8>)]) -> Vec<u8> {
        let mut out = vec![b'd'];
        for (key, value) in entries {
            out.extend(string(key));
            out.extend(value);
        }
        out.push(b'e');
        out
    }

    const TORRENT: &[u8] =
        b"d4:infod6:lengthi1e4:name1:a12:piece lengthi16384e6:pieces20:aaaaaaaaaaaaaaaaaaaaee";

    fn backup(files: &[(&str, &[u8])]) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        for (name, bytes) in files {
            std::fs::write(dir.path().join(name), bytes).unwrap();
        }
        dir
    }

    #[test]
    fn reads_category_tags_and_counters() {
        let hash = info_hash_of_file(TORRENT).unwrap();
        let resume = dict(&[
            ("added_time", int(1_700_000_000)),
            ("completed_time", int(1_700_000_500)),
            ("paused", int(1)),
            ("qBt-category", string("Games/Switch")),
            ("qBt-name", string("Zelda")),
            ("qBt-savePath", string("/data/games")),
            ("qBt-tags", list(&[string("library"), string("keep")])),
            ("seeding_time", int(3600)),
            ("total_downloaded", int(2_000)),
            ("total_uploaded", int(9_000)),
        ]);
        let dir = backup(&[
            (&format!("{hash}.fastresume"), &resume),
            (&format!("{hash}.torrent"), TORRENT),
        ]);

        let items = scan(dir.path()).unwrap();

        assert_eq!(
            items,
            [Imported {
                hash,
                name: Some("Zelda".to_owned()),
                source: AddSource::Bytes(TORRENT.to_vec()),
                save_path: Some("/data/games".into()),
                category: "Games/Switch".to_owned(),
                tags: BTreeSet::from(["keep".to_owned(), "library".to_owned()]),
                added_on: Timestamp::from_second(1_700_000_000).ok(),
                completed_on: Timestamp::from_second(1_700_000_500).ok(),
                uploaded: 9_000,
                downloaded: 2_000,
                seeding_seconds: 3600,
                stopped: true,
            }]
        );
    }

    #[test]
    fn qbt_save_path_wins() {
        let hash = info_hash_of_file(TORRENT).unwrap();
        let both = dict(&[
            ("qBt-savePath", string("/qbt")),
            ("save_path", string("/libtorrent")),
        ]);
        let only_libtorrent = dict(&[("save_path", string("/libtorrent"))]);
        let empty_qbt = dict(&[("qBt-savePath", string("")), ("save_path", string("/lt"))]);
        let neither = dict(&[("total_uploaded", int(1))]);

        let path_of = |resume: &[u8]| {
            let dir = backup(&[
                (&format!("{hash}.fastresume"), resume),
                (&format!("{hash}.torrent"), TORRENT),
            ]);
            scan(dir.path()).unwrap().remove(0).save_path
        };

        assert_eq!(path_of(&both), Some("/qbt".into()));
        assert_eq!(path_of(&only_libtorrent), Some("/libtorrent".into()));
        assert_eq!(path_of(&empty_qbt), Some("/lt".into()));
        assert_eq!(path_of(&neither), None);
    }

    #[test]
    fn torrent_without_file_becomes_a_magnet() {
        let hash = "ab".repeat(20);
        let resume = dict(&[
            ("completed_time", int(0)),
            ("qBt-name", string("Some Album")),
            (
                "trackers",
                list(&[list(&[string("udp://tracker.example:6969/announce")])]),
            ),
        ]);
        let dir = backup(&[(&format!("{hash}.fastresume"), &resume)]);

        let item = scan(dir.path()).unwrap().remove(0);

        let AddSource::Magnet(uri) = &item.source else {
            panic!("expected a magnet, got {:?}", item.source);
        };
        assert_eq!(info_hash_of_magnet(uri), Some(hash.clone()));
        assert!(uri.contains("tr=udp%3A%2F%2Ftracker.example%3A6969%2Fannounce"));
        assert_eq!(item.hash, hash);
        assert_eq!(item.completed_on, None);
    }

    #[test]
    fn damaged_or_foreign_files_are_left_out_without_stopping_the_scan() {
        let hash = info_hash_of_file(TORRENT).unwrap();
        let good = dict(&[("qBt-category", string("Movies"))]);
        let dir = backup(&[
            (&format!("{hash}.fastresume"), &good),
            (&format!("{hash}.torrent"), TORRENT),
            (&format!("{}.fastresume", "cd".repeat(20)), b"d4:save"),
            ("notes.fastresume", &good),
            (&format!("{}.fastresume", "ef".repeat(20)), b"i3e"),
            ("readme.txt", b"hello"),
        ]);

        let items = scan(dir.path()).unwrap();

        assert_eq!(items.len(), 1);
        assert_eq!(items[0].category, "Movies");
        assert!(scan(&dir.path().join("none")).is_err());
    }

    /// A profile the way the system package lays it out under `home`.
    fn native(home: &Path, resumes: usize) -> PathBuf {
        let backup = home.join(".local/share/qBittorrent/BT_backup");
        std::fs::create_dir_all(&backup).unwrap();
        for i in 0..resumes {
            std::fs::write(backup.join(format!("{i:040x}.fastresume")), b"de").unwrap();
        }
        std::fs::create_dir_all(home.join(".config/qBittorrent")).unwrap();
        backup
    }

    const CATEGORIES: &str = r#"{
        "Games": {"download_path": null, "save_path": ""},
        "Games/Switch": {"save_path": "/games/switch"}
    }"#;

    #[test]
    fn detect_describes_the_system_install() {
        let home = tempfile::tempdir().unwrap();
        let backup = native(home.path(), 2);
        std::fs::write(backup.join("notes.txt"), b"x").unwrap();
        let config = home.path().join(".config/qBittorrent");
        std::fs::write(config.join("categories.json"), CATEGORIES).unwrap();
        std::fs::write(config.join("lockfile"), b"").unwrap();

        let source = detect(home.path());

        assert_eq!(
            source,
            Some(Source {
                bt_backup: backup,
                torrents: 2,
                categories_file: Some(config.join("categories.json")),
                categories: 2,
                running: true,
            })
        );
    }

    #[test]
    fn detect_falls_back_to_the_flatpak_install() {
        let home = tempfile::tempdir().unwrap();
        native(home.path(), 0);
        let app = home.path().join(".var/app/org.qbittorrent.qBittorrent");
        let backup = app.join("data/qBittorrent/BT_backup");
        std::fs::create_dir_all(&backup).unwrap();
        std::fs::write(
            backup.join(format!("{}.fastresume", "ab".repeat(20))),
            b"de",
        )
        .unwrap();
        std::fs::create_dir_all(app.join("config/qBittorrent")).unwrap();
        std::fs::write(app.join("config/qBittorrent/categories.json"), CATEGORIES).unwrap();

        let source = detect(home.path()).unwrap();

        assert_eq!(source.bt_backup, backup);
        assert_eq!(source.categories, 2);
        assert!(!source.running);
    }

    #[test]
    fn detect_finds_nothing_without_resume_files() {
        let home = tempfile::tempdir().unwrap();
        native(home.path(), 0);

        assert_eq!(detect(home.path()), None);
        assert_eq!(detect(&home.path().join("nobody")), None);
    }

    #[test]
    fn a_loose_folder_is_a_source_without_categories() {
        let dir = backup(&[(&format!("{}.fastresume", "ab".repeat(20)), b"de")]);

        let source = Source::at(dir.path()).unwrap();

        assert_eq!(source.torrents, 1);
        assert_eq!(source.categories_file, None);
        assert_eq!(source.categories, 0);
        assert!(!source.running);
    }

    #[test]
    fn categories_come_with_their_folders() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("categories.json");
        std::fs::write(&file, CATEGORIES).unwrap();

        let categories = read_categories(&file).unwrap();

        assert_eq!(
            categories,
            [
                ("Games".to_owned(), None),
                ("Games/Switch".to_owned(), Some("/games/switch".into())),
            ]
        );
    }

    #[test]
    fn a_damaged_categories_file_is_an_error_that_names_it() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("categories.json");
        std::fs::write(&file, "[1, 2").unwrap();

        let err = read_categories(&file).unwrap_err().to_string();

        assert!(err.contains("categories.json"), "{err}");
        assert!(read_categories(&dir.path().join("missing.json")).is_err());
    }
}
