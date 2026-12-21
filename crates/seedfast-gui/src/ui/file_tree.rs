//! A torrent's files as folders that fold, each with a box that sets every
//! file inside it. The add dialog and the detail's Files tab draw the same
//! tree.

use std::cmp::Ordering;
use std::collections::BTreeSet;
use std::ffi::OsStr;
use std::ops::Range;
use std::path::Path;
use std::sync::Arc;

use egui::accesskit::Toggled;
use egui::{
    Align, Checkbox, Id, Label, RichText, ScrollArea, Sense, Stroke, Ui, Vec2, WidgetInfo,
    WidgetType,
};
use seedfast_core::engine::FileEntry;

use super::format;
use super::widgets::{list_row, row_cell};
use crate::icons::Icon;
use crate::theme::{self, Palette, size, space};

const INDENT: f32 = 18.0;
const CHEVRON: f32 = 12.0;
const PERCENT_WIDTH: f32 = 56.0;
const SIZE_WIDTH: f32 = 84.0;
const KEEP_ONE: &str = "At least one file must be downloaded";

pub struct Options<'a> {
    /// What a ticked box does to a file, as its label says it: `Download`.
    pub verb: &'a str,
    /// Shows how much of each row is on disk.
    pub progress: bool,
    pub wanted: &'a dyn Fn(&FileEntry) -> bool,
    /// The last wanted file cannot be unticked.
    pub keep_one: bool,
    pub row_height: f32,
}

impl std::fmt::Debug for Options<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Options")
            .field("verb", &self.verb)
            .field("progress", &self.progress)
            .field("keep_one", &self.keep_one)
            .field("row_height", &self.row_height)
            .finish_non_exhaustive()
    }
}

/// One click on a box.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    /// `FileEntry::index` of every file the click flips.
    pub indices: Vec<usize>,
    pub wanted: bool,
}

impl Change {
    /// `FileEntry::index` of every file wanted once the click is applied.
    #[must_use]
    pub fn wanted_after(
        &self,
        files: &[FileEntry],
        wanted: impl Fn(&FileEntry) -> bool,
    ) -> Vec<usize> {
        let flipped: BTreeSet<usize> = self.indices.iter().copied().collect();
        files
            .iter()
            .filter(|file| wanted(file) != flipped.contains(&file.index))
            .map(|file| file.index)
            .collect()
    }
}

struct Node {
    name: String,
    /// From the torrent's folder down, as the box's label says it.
    path: String,
    depth: u16,
    size: u64,
    folder: bool,
    /// Its files in `Tree::leaves`: one for a file, all below for a folder.
    leaves: Range<usize>,
    /// The node after this one and everything inside it.
    end: usize,
}

struct Tree {
    /// Every folder followed by what is inside it.
    nodes: Vec<Node>,
    /// Positions in the file slice, in the order the tree shows them.
    leaves: Vec<usize>,
}

impl Tree {
    fn build(root_name: &str, files: &[FileEntry]) -> Self {
        let mut leaves: Vec<usize> = (0..files.len()).collect();
        leaves.sort_by(|&a, &b| shown_before(&files[a].path, &files[b].path));
        let mut nodes: Vec<Node> = Vec::with_capacity(files.len() + 1);
        let mut open: Vec<usize> = Vec::new();
        for (leaf, &position) in leaves.iter().enumerate() {
            let file = &files[position];
            let parts: Vec<_> = file.path.iter().map(OsStr::to_string_lossy).collect();
            let folders = parts.len().saturating_sub(1);
            let shared = open
                .iter()
                .zip(&parts[..folders])
                .take_while(|&(&node, part)| nodes[node].name == **part)
                .count();
            close(&mut nodes, &mut open, shared, leaf);
            for part in &parts[shared..folders] {
                let path = match open.last() {
                    Some(&parent) => format!("{}/{part}", nodes[parent].path),
                    None => part.to_string(),
                };
                let index = nodes.len();
                nodes.push(Node {
                    name: part.to_string(),
                    path,
                    depth: depth(open.len()),
                    size: 0,
                    folder: true,
                    leaves: leaf..leaf,
                    end: index,
                });
                open.push(index);
            }
            for &folder in &open {
                nodes[folder].size = nodes[folder].size.saturating_add(file.size);
            }
            let index = nodes.len();
            let (name, path) = match parts.last() {
                Some(name) => (name.to_string(), file.path.display().to_string()),
                None => (root_name.to_owned(), root_name.to_owned()),
            };
            nodes.push(Node {
                name,
                path,
                depth: depth(open.len()),
                size: file.size,
                folder: false,
                leaves: leaf..leaf + 1,
                end: index + 1,
            });
        }
        close(&mut nodes, &mut open, 0, leaves.len());
        let mut tree = Self { nodes, leaves };
        if tree.top_entries() > 1 {
            tree.hang_from(root_name);
        }
        tree
    }

    fn top_entries(&self) -> usize {
        let mut count = 0;
        let mut node = 0;
        while let Some(current) = self.nodes.get(node) {
            count += 1;
            node = current.end;
        }
        count
    }

    /// Puts one row above everything, so there is a box for the whole torrent.
    fn hang_from(&mut self, root_name: &str) {
        for node in &mut self.nodes {
            node.depth = node.depth.saturating_add(1);
            node.end += 1;
        }
        let size = self
            .nodes
            .iter()
            .filter(|node| !node.folder)
            .fold(0_u64, |sum, node| sum.saturating_add(node.size));
        self.nodes.insert(
            0,
            Node {
                name: root_name.to_owned(),
                path: root_name.to_owned(),
                depth: 0,
                size,
                folder: true,
                leaves: 0..self.leaves.len(),
                end: self.nodes.len() + 1,
            },
        );
    }

    /// The nodes on screen, top to bottom: a closed folder hides what is in it.
    fn rows(&self, open: &BTreeSet<usize>) -> Arc<[usize]> {
        let mut rows = Vec::new();
        let mut node = 0;
        while let Some(current) = self.nodes.get(node) {
            rows.push(node);
            node = if current.folder && !open.contains(&node) {
                current.end
            } else {
                node + 1
            };
        }
        rows.into()
    }
}

fn close(nodes: &mut [Node], open: &mut Vec<usize>, keep: usize, leaf: usize) {
    let end = nodes.len();
    for folder in open.drain(keep..) {
        nodes[folder].leaves.end = leaf;
        nodes[folder].end = end;
    }
}

fn depth(folders_above: usize) -> u16 {
    u16::try_from(folders_above).unwrap_or(u16::MAX)
}

/// Folders before files, then by name without regard to case.
fn shown_before(a: &Path, b: &Path) -> Ordering {
    let (mut left, mut right) = (a.iter().peekable(), b.iter().peekable());
    loop {
        match (left.next(), right.next()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(x), Some(y)) if x == y => {}
            (Some(x), Some(y)) => {
                let folders = right.peek().is_some().cmp(&left.peek().is_some());
                return folders.then_with(|| caseless(x, y)).then_with(|| x.cmp(y));
            }
        }
    }
}

fn caseless(a: &OsStr, b: &OsStr) -> Ordering {
    let (a, b) = (a.to_string_lossy(), b.to_string_lossy());
    a.chars()
        .flat_map(char::to_lowercase)
        .cmp(b.chars().flat_map(char::to_lowercase))
}

/// The tree and its open folders, kept between frames so that drawing costs
/// the rows in view and not the file count.
#[derive(Clone)]
struct Shown {
    /// The torrent and file count it was built for; another one rebuilds it.
    built_for: Id,
    tree: Arc<Tree>,
    open: Arc<BTreeSet<usize>>,
    rows: Arc<[usize]>,
}

impl Shown {
    fn load(ui: &Ui, id: Id, built_for: Id, root_name: &str, files: &[FileEntry]) -> Self {
        let kept = ui.data(|data| data.get_temp::<Self>(id));
        if let Some(shown) = kept.filter(|shown| shown.built_for == built_for) {
            return shown;
        }
        let tree = Tree::build(root_name, files);
        let top_folder = tree.nodes.first().filter(|node| node.folder).map(|_| 0);
        let open: BTreeSet<usize> = top_folder.into_iter().collect();
        let shown = Self {
            built_for,
            rows: tree.rows(&open),
            tree: Arc::new(tree),
            open: Arc::new(open),
        };
        ui.data_mut(|data| data.insert_temp(id, shown.clone()));
        shown
    }

    fn fold(&self, ui: &Ui, id: Id, node: usize) {
        let mut open = (*self.open).clone();
        if !open.remove(&node) {
            open.insert(node);
        }
        let next = Self {
            built_for: self.built_for,
            rows: self.tree.rows(&open),
            tree: Arc::clone(&self.tree),
            open: Arc::new(open),
        };
        ui.data_mut(|data| data.insert_temp(id, next));
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tick {
    None,
    Some,
    All,
}

enum Clicked {
    Box(Change),
    Fold(usize),
}

struct Rows<'a> {
    shown: &'a Shown,
    files: &'a [FileEntry],
    options: &'a Options<'a>,
    palette: &'a Palette,
    /// Files wanted in the whole torrent; counted only for `keep_one`.
    wanted: usize,
}

impl Rows<'_> {
    fn row(&self, ui: &mut Ui, index: usize) -> Option<Clicked> {
        let node = &self.shown.tree.nodes[index];
        let inside = &self.shown.tree.leaves[node.leaves.clone()];
        let (mut kept, mut done) = (0_usize, 0_u64);
        for &position in inside {
            let file = &self.files[position];
            kept += usize::from((self.options.wanted)(file));
            done = done.saturating_add(file.done.min(file.size));
        }
        let tick = match kept {
            0 => Tick::None,
            all if all == inside.len() => Tick::All,
            _ => Tick::Some,
        };
        let open = self.shown.open.contains(&index);
        let mut clicked = None;
        let height = self.options.row_height;
        let response = list_row(ui, height, |ui| {
            ui.spacing_mut().item_spacing.x = space::S;
            ui.add_space(f32::from(node.depth) * INDENT);
            let (chevron, _) = ui.allocate_exact_size(Vec2::splat(CHEVRON), Sense::hover());
            if node.folder {
                let icon = if open {
                    Icon::ChevronDown
                } else {
                    Icon::ChevronRight
                };
                icon.image(self.palette.dim, CHEVRON).paint_at(ui, chevron);
            }
            if let Some(wanted) = self.tick_box(ui, node, tick, kept) {
                clicked = Some(Clicked::Box(Change {
                    indices: inside
                        .iter()
                        .map(|&position| &self.files[position])
                        .filter(|file| (self.options.wanted)(file) != wanted)
                        .map(|file| file.index)
                        .collect(),
                    wanted,
                }));
            }
            self.cells(ui, node, tick, done);
        });
        if node.folder {
            response.widget_info(|| {
                let verb = if open { "Collapse" } else { "Expand" };
                WidgetInfo::labeled(WidgetType::Button, true, format!("{verb} {}", node.path))
            });
            if response.clicked() {
                clicked = Some(Clicked::Fold(index));
            }
        }
        clicked
    }

    /// What the box was set to, when it was clicked.
    fn tick_box(&self, ui: &mut Ui, node: &Node, tick: Tick, kept: usize) -> Option<bool> {
        let locked = self.options.keep_one && tick == Tick::All && kept == self.wanted;
        let mut checked = tick == Tick::All;
        ui.visuals_mut().widgets.inactive.bg_stroke = Stroke::new(1.0, self.palette.dim);
        let mixed = tick == Tick::Some;
        let response = ui.add_enabled(
            !locked,
            Checkbox::without_text(&mut checked).indeterminate(mixed),
        );
        response.widget_info(|| {
            let label = format!("{} {}", self.options.verb, node.path);
            if mixed {
                WidgetInfo::labeled(WidgetType::Checkbox, !locked, label)
            } else {
                WidgetInfo::selected(WidgetType::Checkbox, !locked, checked, label)
            }
        });
        if mixed {
            ui.ctx().accesskit_node_builder(response.id, |builder| {
                builder.set_toggled(Toggled::Mixed);
            });
        }
        let changed = response.changed();
        response.on_disabled_hover_text(KEEP_ONE);
        changed.then_some(checked)
    }

    fn cells(&self, ui: &mut Ui, node: &Node, tick: Tick, done: u64) {
        let palette = self.palette;
        let height = self.options.row_height;
        let color = if tick == Tick::None {
            palette.dim
        } else {
            palette.text
        };
        let percent_width = if self.options.progress {
            PERCENT_WIDTH + space::S
        } else {
            0.0
        };
        let name_width =
            (ui.available_width() - percent_width - SIZE_WIDTH - space::S).max(size::ICON);
        row_cell(ui, Vec2::new(name_width, height), Align::Min, |ui| {
            let name = RichText::new(&node.name).font(theme::body()).color(color);
            ui.add(Label::new(name).truncate().selectable(false))
                .on_hover_text(&node.path);
        });
        let figure = |ui: &mut Ui, width: f32, text: String| {
            row_cell(ui, Vec2::new(width, height), Align::Max, |ui| {
                let text = RichText::new(text)
                    .font(theme::callout())
                    .color(palette.secondary);
                ui.add(Label::new(text).selectable(false));
            });
        };
        if self.options.progress {
            figure(ui, PERCENT_WIDTH, percent(done, node.size));
        }
        figure(ui, SIZE_WIDTH, format::bytes(node.size));
    }
}

fn percent(done: u64, size: u64) -> String {
    if size == 0 {
        return "100%".to_owned();
    }
    let percent = u128::from(done.min(size)) * 100 / u128::from(size);
    format!("{percent}%")
}

/// Draws `files` as a tree that fills the space it is given. `salt` tells
/// two trees on screen apart; `key` names the torrent, and the tree is built
/// again only when it or the file count changes. `root_name` is the row
/// everything hangs from when the torrent has more than one entry at the top.
pub fn show(
    ui: &mut Ui,
    salt: &str,
    key: &str,
    root_name: &str,
    files: &[FileEntry],
    options: &Options<'_>,
) -> Option<Change> {
    let id = Id::new(("file-tree", salt));
    let built_for = Id::new((key, root_name, files.len()));
    let shown = Shown::load(ui, id, built_for, root_name, files);
    let wanted = if options.keep_one {
        files.iter().filter(|file| (options.wanted)(file)).count()
    } else {
        0
    };
    let palette = theme::palette(ui.ctx());
    let rows = Rows {
        shown: &shown,
        files,
        options,
        palette: &palette,
        wanted,
    };
    let mut clicked = None;
    ScrollArea::vertical()
        .id_salt(id)
        .auto_shrink([false, false])
        .show_rows(ui, options.row_height, shown.rows.len(), |ui, range| {
            ui.spacing_mut().item_spacing.y = 0.0;
            for &index in &shown.rows[range] {
                if let Some(click) = rows.row(ui, index) {
                    clicked = Some(click);
                }
            }
        });
    match clicked? {
        Clicked::Box(change) => Some(change),
        Clicked::Fold(node) => {
            shown.fold(ui, id, node);
            None
        }
    }
}
