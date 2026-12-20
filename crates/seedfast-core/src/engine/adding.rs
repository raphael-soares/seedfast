//! What the `[adding]` settings do to a torrent on its way in: files skipped
//! by name, a copy of the `.torrent` and trackers from a list on the web.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use super::{Engine, lock};
use crate::config::Adding;
use crate::torrent_file::info_hash_of_file;

/// The tracker list is fetched again this often.
const REFRESH: Duration = Duration::from_hours(24);
const FETCH_TIMEOUT: Duration = Duration::from_secs(30);
const MAX_LIST_BYTES: usize = 1024 * 1024;

/// Case-insensitive glob on a file's name: `*` is any run of characters,
/// `?` is one.
pub(super) fn matches(pattern: &str, file_name: &str) -> bool {
    let pattern: Vec<char> = pattern.chars().flat_map(char::to_lowercase).collect();
    let name: Vec<char> = file_name.chars().flat_map(char::to_lowercase).collect();
    let (mut p, mut n) = (0, 0);
    let mut star: Option<(usize, usize)> = None;
    while n < name.len() {
        match pattern.get(p) {
            Some('*') => {
                star = Some((p, n));
                p += 1;
            }
            Some(c) if *c == '?' || *c == name[n] => {
                p += 1;
                n += 1;
            }
            _ => match star {
                Some((at, taken)) => {
                    star = Some((at, taken + 1));
                    p = at + 1;
                    n = taken + 1;
                }
                None => return false,
            },
        }
    }
    pattern[p..].iter().all(|c| *c == '*')
}

/// The file at `path` (inside the torrent) is skipped by one of `patterns`.
pub(super) fn skipped(patterns: &[String], path: &Path) -> bool {
    let Some(name) = path.file_name().map(|name| name.to_string_lossy()) else {
        return false;
    };
    patterns.iter().any(|pattern| matches(pattern, &name))
}

fn holds(path: &Path, hash: &str) -> bool {
    std::fs::read(path).is_ok_and(|bytes| info_hash_of_file(&bytes).is_ok_and(|have| have == hash))
}

/// `<name>.torrent`, or `<name>-<hash>.torrent` when that file holds another
/// torrent. `None` when this torrent is already there.
pub(super) fn copy_target(dir: &Path, name: &str, hash: &str) -> Option<PathBuf> {
    let name = name.replace(['/', '\0'], "_");
    let plain = dir.join(format!("{name}.torrent"));
    if !plain.exists() {
        return Some(plain);
    }
    let own = dir.join(format!("{name}-{hash}.torrent"));
    (!holds(&plain, hash) && !holds(&own, hash)).then_some(own)
}

pub(super) fn write_copy(dir: &Path, name: &str, hash: &str, bytes: &[u8]) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    match copy_target(dir, name, hash) {
        Some(target) => std::fs::write(target, bytes),
        None => Ok(()),
    }
}

/// One URL per line; anything that is not a URL with a scheme is dropped.
pub(super) fn parse_tracker_list(text: &str) -> Vec<String> {
    text.lines()
        .map(str::trim)
        .filter(|line| {
            line.split_once("://").is_some_and(|(scheme, rest)| {
                scheme.starts_with(|c: char| c.is_ascii_alphabetic())
                    && scheme
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c))
                    && !rest.is_empty()
                    && !rest.contains(char::is_whitespace)
            })
        })
        .map(str::to_owned)
        .collect()
}

/// The last list a fetch saved; empty when there is none.
pub(super) fn cached(path: &Path) -> Vec<String> {
    std::fs::read_to_string(path)
        .map(|text| parse_tracker_list(&text))
        .unwrap_or_default()
}

async fn fetch(url: &str) -> Result<Vec<String>, String> {
    let fail = |err: reqwest::Error| err.to_string();
    let client = reqwest::Client::builder()
        .timeout(FETCH_TIMEOUT)
        .build()
        .map_err(fail)?;
    let mut response = client
        .get(url)
        .send()
        .await
        .and_then(reqwest::Response::error_for_status)
        .map_err(fail)?;
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(fail)? {
        if body.len() + chunk.len() > MAX_LIST_BYTES {
            return Err("it is larger than 1 MiB".to_owned());
        }
        body.extend_from_slice(&chunk);
    }
    let list = parse_tracker_list(&String::from_utf8_lossy(&body));
    if list.is_empty() {
        Err("it has no tracker URL".to_owned())
    } else {
        Ok(list)
    }
}

impl Engine {
    /// Takes effect on the next torrent added. A changed tracker list URL is
    /// fetched now.
    pub fn set_adding(&self, adding: &Adding) {
        let refetch = {
            let mut have = lock(&self.inner.adding);
            let changed = have.tracker_list_url != adding.tracker_list_url;
            have.clone_from(adding);
            changed
        };
        if refetch {
            self.start_refresh();
        }
    }

    /// Trackers a public torrent gets besides its own: the last good list,
    /// while a list URL is set.
    pub(super) fn extra_trackers(&self) -> Vec<String> {
        if lock(&self.inner.adding).tracker_list_url.is_empty() {
            Vec::new()
        } else {
            lock(&self.inner.trackers).clone()
        }
    }

    /// Fetches the tracker list now and once a day, replacing the task that
    /// fetched the previous URL. A fetch that fails keeps the last list.
    pub(super) fn start_refresh(&self) {
        let url = lock(&self.inner.adding).tracker_list_url.clone();
        let mut refresh = lock(&self.inner.refresh);
        if let Some(old) = refresh.take() {
            old.abort();
        }
        if url.is_empty() {
            return;
        }
        let inner = Arc::downgrade(&self.inner);
        let task = self.inner.runtime.spawn(async move {
            loop {
                let fetched = fetch(&url).await;
                let Some(inner) = inner.upgrade() else {
                    return;
                };
                match fetched {
                    Ok(list) => {
                        let mut text = list.join("\n");
                        text.push('\n');
                        if let Err(err) = fastframe_file::write(&inner.tracker_file, text) {
                            log::warn!("{}: {err}", inner.tracker_file.display());
                        }
                        *lock(&inner.trackers) = list;
                    }
                    Err(why) => log::warn!(
                        "The tracker list at {url} could not be fetched, keeping the last one: {why}"
                    ),
                }
                drop(inner);
                tokio::time::sleep(REFRESH).await;
            }
        });
        *refresh = Some(task.abort_handle());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A torrent file whose info dictionary is only a name.
    fn torrent(name: &str) -> Vec<u8> {
        format!("d4:infod4:name{}:{name}ee", name.len()).into_bytes()
    }

    #[test]
    fn patterns_match_the_name_ignoring_case() {
        assert!(matches("*.scr", "Setup.SCR"));
        assert!(!matches("*.scr", "scr.txt"));
        assert!(matches("*sample*", "Movie.Sample.mkv"));
        assert!(matches("?.nfo", "a.nfo"));
        assert!(!matches("?.nfo", "ab.nfo"));
        assert!(matches("*", ""));
        assert!(!matches("", "a"));
    }

    #[test]
    fn a_pattern_looks_at_the_name_not_the_folders() {
        let patterns = ["sample*".to_owned()];

        assert!(skipped(&patterns, Path::new("Movie/sample.mkv")));
        assert!(!skipped(&patterns, Path::new("sample/movie.mkv")));
    }

    #[test]
    fn the_copy_is_named_after_the_torrent() {
        let dir = tempfile::tempdir().unwrap();
        let ours = torrent("Ubuntu");
        let hash = info_hash_of_file(&ours).unwrap();
        let plain = dir.path().join("Ubuntu.torrent");

        assert_eq!(
            copy_target(dir.path(), "Ubuntu", &hash),
            Some(plain.clone())
        );
        assert_eq!(
            copy_target(dir.path(), "a/b", &hash),
            Some(dir.path().join("a_b.torrent"))
        );

        std::fs::write(&plain, torrent("Another")).unwrap();
        let own = dir.path().join(format!("Ubuntu-{hash}.torrent"));
        assert_eq!(copy_target(dir.path(), "Ubuntu", &hash), Some(own.clone()));

        std::fs::write(&own, &ours).unwrap();
        assert_eq!(copy_target(dir.path(), "Ubuntu", &hash), None);

        std::fs::remove_file(&own).unwrap();
        std::fs::write(&plain, &ours).unwrap();
        assert_eq!(copy_target(dir.path(), "Ubuntu", &hash), None);
    }

    #[test]
    fn the_tracker_list_keeps_only_urls() {
        let text = "\n# best trackers, see https://example.org\n\n  udp://t.example:6969/announce  \nnot a url\n";

        assert_eq!(parse_tracker_list(text), ["udp://t.example:6969/announce"]);
    }
}
