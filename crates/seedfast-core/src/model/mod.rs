//! The torrents as the window, the API and the CLI see them, and the views
//! derived from a list of them.

mod category;
mod filter;
mod torrent;

use std::collections::{BTreeMap, BTreeSet};

pub use category::CategoryNode;
pub use filter::{Filter, StateFilter};
pub use torrent::{ServerState, State, Torrent, Transfer};

/// The category tree with torrent counts: the categories the store knows
/// plus any a torrent uses.
#[must_use]
pub fn categories<'k>(
    known: impl IntoIterator<Item = &'k str>,
    torrents: &[Torrent],
) -> Vec<CategoryNode> {
    let used: Vec<&str> = torrents
        .iter()
        .map(|t| t.category.as_str())
        .filter(|category| !category.is_empty())
        .collect();
    let paths: BTreeSet<String> = known
        .into_iter()
        .map(ToOwned::to_owned)
        .chain(used.iter().map(|c| (*c).to_owned()))
        .collect();
    category::tree(paths.iter().map(String::as_str), &used)
}

/// Every tag in use, sorted.
#[must_use]
pub fn tags(torrents: &[Torrent]) -> Vec<String> {
    torrents
        .iter()
        .flat_map(|t| t.tags.iter().cloned())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect()
}

/// Tracker hosts and how many torrents use each.
#[must_use]
pub fn trackers(torrents: &[Torrent]) -> Vec<(String, usize)> {
    let mut by_host: BTreeMap<&str, usize> = BTreeMap::new();
    for torrent in torrents {
        let hosts: BTreeSet<&str> = torrent.trackers.iter().map(String::as_str).collect();
        for host in hosts {
            *by_host.entry(host).or_default() += 1;
        }
    }
    by_host
        .into_iter()
        .map(|(host, count)| (host.to_owned(), count))
        .collect()
}

/// The host of a tracker URL, as the sidebar groups them.
#[must_use]
pub fn host(url: &str) -> &str {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    let authority = rest.split('/').next().unwrap_or_default();
    if let Some(bracketed) = authority.strip_prefix('[') {
        return bracketed.split(']').next().unwrap_or_default();
    }
    authority.split(':').next().unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn torrent(category: &str, tags: &[&str], trackers: &[&str]) -> Torrent {
        Torrent {
            category: category.into(),
            tags: tags.iter().map(|t| (*t).to_owned()).collect(),
            trackers: trackers.iter().map(|t| (*t).to_owned()).collect(),
            ..Torrent::default()
        }
    }

    #[test]
    fn nested_categories_count_their_children() {
        let list = [
            torrent("Games/Switch", &[], &[]),
            torrent("Games", &[], &[]),
            torrent("", &[], &[]),
        ];

        let tree = categories(["Movies"], &list);

        assert_eq!(tree.len(), 2);
        assert_eq!((tree[0].path.as_str(), tree[0].count), ("Games", 2));
        assert_eq!(tree[0].children[0].count, 1);
        assert_eq!((tree[1].path.as_str(), tree[1].count), ("Movies", 0));
    }

    #[test]
    fn trackers_count_each_torrent_once_per_host() {
        let list = [
            torrent("", &["a"], &["t.example", "t.example"]),
            torrent("", &["b", "a"], &["t.example", "o.example"]),
        ];

        assert_eq!(
            trackers(&list),
            [("o.example".to_owned(), 1), ("t.example".to_owned(), 2)]
        );
        assert_eq!(tags(&list), ["a", "b"]);
    }

    #[test]
    fn host_strips_scheme_port_and_path() {
        assert_eq!(host("udp://t.example:1337/announce"), "t.example");
        assert_eq!(host("http://[::1]:80/a"), "::1");
    }
}
