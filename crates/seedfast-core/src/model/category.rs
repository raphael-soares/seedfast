use super::filter::in_category;

/// One category in the sidebar tree, `Games/Switch` under `Games`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CategoryNode {
    /// The last segment of the path.
    pub name: String,
    pub path: String,
    /// Torrents in this category or any below it.
    pub count: usize,
    pub children: Vec<CategoryNode>,
}

/// The tree of `paths` (missing parents included), sorted by name.
pub(crate) fn tree<'a>(
    paths: impl IntoIterator<Item = &'a str>,
    categories_of_torrents: &[&str],
) -> Vec<CategoryNode> {
    let mut roots: Vec<CategoryNode> = Vec::new();
    for path in paths {
        let mut level = &mut roots;
        let mut full = String::new();
        for segment in path.split('/').filter(|s| !s.is_empty()) {
            if !full.is_empty() {
                full.push('/');
            }
            full.push_str(segment);
            let index = if let Some(index) = level.iter().position(|n| n.name == segment) {
                index
            } else {
                level.push(CategoryNode {
                    name: segment.to_owned(),
                    path: full.clone(),
                    count: categories_of_torrents
                        .iter()
                        .filter(|category| in_category(category, &full))
                        .count(),
                    children: Vec::new(),
                });
                level.len() - 1
            };
            level = &mut level[index].children;
        }
    }
    sort(&mut roots);
    roots
}

fn sort(nodes: &mut [CategoryNode]) {
    nodes.sort_by_key(|node| node.name.to_lowercase());
    for node in nodes {
        sort(&mut node.children);
    }
}
