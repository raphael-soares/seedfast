//! Bringing torrents over from qBittorrent: [`scan`] reads its `BT_backup`
//! folder, [`Engine::import`] adds what it found with the category, tags and
//! counters qBittorrent kept.

use std::collections::BTreeSet;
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
}

#[derive(Debug, thiserror::Error)]
pub enum ImportError {
    #[error("Can't read {path}: {detail}")]
    Io { path: String, detail: String },
}

impl ImportError {
    fn io(path: &Path, err: &std::io::Error) -> Self {
        Self::Io {
            path: path.display().to_string(),
            detail: err.to_string(),
        }
    }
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
    pub async fn import(&self, items: Vec<Imported>) -> ImportReport {
        let mut report = ImportReport::default();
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
}
