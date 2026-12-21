//! A torrent's files as folders that fold, each with a box that sets every
//! file inside it, under one row that counts them and sets them all. The add
//! dialog and the detail's Files tab draw the same tree.

use std::cmp::Ordering;
use std::collections::{BTreeSet, HashMap};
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
use super::widgets::{plain_row, row_cell};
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
    size: u64,
    /// Whether any row folds, so a flat list keeps no room for chevrons.
    folds: bool,
}

impl Tree {
    fn build(files: &[FileEntry]) -> Self {
        let weights = folder_weights(files);
        let mut leaves: Vec<usize> = (0..files.len()).collect();
        leaves.sort_by(|&a, &b| shown_before(&weights, &files[a], &files[b]));
        let mut nodes: Vec<Node> = Vec::with_capacity(files.len() + 1);
        let mut open: Vec<usize> = Vec::new();
        let mut size = 0_u64;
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
            size = size.saturating_add(file.size);
            let index = nodes.len();
            nodes.push(Node {
                name: parts.last().map(ToString::to_string).unwrap_or_default(),
                path: file.path.display().to_string(),
                depth: depth(open.len()),
                size: file.size,
                folder: false,
                leaves: leaf..leaf + 1,
                end: index + 1,
            });
        }
        close(&mut nodes, &mut open, 0, leaves.len());
        let mut tree = Self {
            nodes,
            leaves,
            size,
            folds: false,
        };
        tree.drop_own_folder();
        tree.folds = tree.nodes.iter().any(|node| node.folder);
        tree
    }

    /// A folder that holds the whole torrent says nothing the window's title
    /// does not: what is inside it moves up to the top. Paths keep its name.
    fn drop_own_folder(&mut self) {
        let alone = self
            .nodes
            .first()
            .is_some_and(|top| top.folder && top.end == self.nodes.len());
        if !alone {
            return;
        }
        self.nodes.remove(0);
        for node in &mut self.nodes {
            node.depth = node.depth.saturating_sub(1);
            node.end -= 1;
        }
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

fn folder_weights(files: &[FileEntry]) -> HashMap<&Path, u64> {
    let mut weights: HashMap<&Path, u64> = HashMap::new();
    for file in files {
        for folder in file.path.ancestors().skip(1) {
            if folder.as_os_str().is_empty() {
                break;
            }
            let weight = weights.entry(folder).or_default();
            *weight = weight.saturating_add(file.size);
        }
    }
    weights
}

/// What stands for `file` among the entries `depth` folders down: the file
/// itself, or the folder on its way.
struct Entry<'a> {
    name: &'a OsStr,
    weight: u64,
    folder: bool,
}

fn entry_at<'a>(
    weights: &HashMap<&Path, u64>,
    file: &'a FileEntry,
    parts: usize,
    depth: usize,
) -> Option<Entry<'a>> {
    let below = parts.checked_sub(depth + 1)?;
    let path = file.path.ancestors().nth(below)?;
    let folder = below > 0;
    Some(Entry {
        name: path.file_name()?,
        weight: if folder {
            weights.get(path).copied().unwrap_or(0)
        } else {
            file.size
        },
        folder,
    })
}

/// Larger first within a folder, a folder weighing what is below it; then by
/// name without regard to case.
fn shown_before(weights: &HashMap<&Path, u64>, a: &FileEntry, b: &FileEntry) -> Ordering {
    let (left_parts, right_parts) = (a.path.iter().count(), b.path.iter().count());
    let shared = a
        .path
        .iter()
        .zip(b.path.iter())
        .take_while(|(x, y)| x == y)
        .count();
    // A file and a folder of one name are two entries of the same folder.
    let depth = shared
        .min(left_parts.saturating_sub(1))
        .min(right_parts.saturating_sub(1));
    let left = entry_at(weights, a, left_parts, depth);
    let right = entry_at(weights, b, right_parts, depth);
    match (left, right) {
        (None, None) => Ordering::Equal,
        (None, Some(_)) => Ordering::Less,
        (Some(_), None) => Ordering::Greater,
        (Some(left), Some(right)) => right
            .weight
            .cmp(&left.weight)
            .then_with(|| caseless(left.name, right.name))
            .then_with(|| left.name.cmp(right.name))
            .then_with(|| left.folder.cmp(&right.folder)),
    }
}

fn caseless(a: &OsStr, b: &OsStr) -> Ordering {
    let (a, b) = (a.to_string_lossy(), b.to_string_lossy());
    a.chars()
        .flat_map(char::to_lowercase)
        .cmp(b.chars().flat_map(char::to_lowercase))
}

/// The tree and its open folders, kept between frames so that the build is
/// paid once and the scroll area draws only the rows in view.
#[derive(Clone)]
struct Shown {
    /// The torrent and file count it was built for; another one rebuilds it.
    built_for: Id,
    tree: Arc<Tree>,
    open: Arc<BTreeSet<usize>>,
    rows: Arc<[usize]>,
}

impl Shown {
    fn load(ui: &Ui, id: Id, built_for: Id, files: &[FileEntry]) -> Self {
        let kept = ui.data(|data| data.get_temp::<Self>(id));
        if let Some(shown) = kept.filter(|shown| shown.built_for == built_for) {
            return shown;
        }
        let tree = Tree::build(files);
        let open = BTreeSet::new();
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

impl Tick {
    fn of(kept: usize, all: usize) -> Self {
        match kept {
            0 => Self::None,
            kept if kept == all => Self::All,
            _ => Self::Some,
        }
    }
}

enum Clicked {
    Box(Change),
    Fold(usize),
}

struct Line<'a> {
    text: &'a str,
    hover: Option<&'a str>,
    tick: Tick,
    done: u64,
    size: u64,
}

struct Rows<'a> {
    shown: &'a Shown,
    files: &'a [FileEntry],
    options: &'a Options<'a>,
    palette: &'a Palette,
    /// Files wanted in the whole torrent.
    wanted: usize,
    /// Bytes on disk in the whole torrent.
    done: u64,
}

impl Rows<'_> {
    fn change<'f>(&self, files: impl Iterator<Item = &'f FileEntry>, wanted: bool) -> Change {
        Change {
            indices: files
                .filter(|file| (self.options.wanted)(file) != wanted)
                .map(|file| file.index)
                .collect(),
            wanted,
        }
    }

    fn gutter(&self, ui: &mut Ui) -> Option<egui::Rect> {
        self.shown.tree.folds.then(|| {
            ui.allocate_exact_size(Vec2::splat(CHEVRON), Sense::hover())
                .0
        })
    }

    fn summary(&self, ui: &mut Ui) -> Option<Change> {
        let count = self.files.len();
        let tick = Tick::of(self.wanted, count);
        let text = if count == 1 {
            "1 file".to_owned()
        } else {
            format!("{count} files")
        };
        let mut change = None;
        let row = plain_row(ui, self.options.row_height, |ui| {
            ui.spacing_mut().item_spacing.x = space::S;
            self.gutter(ui);
            if let Some(wanted) = self.tick_box(ui, "all files", tick, self.wanted) {
                change = Some(self.change(self.files.iter(), wanted));
            }
            self.cells(
                ui,
                &Line {
                    text: &text,
                    hover: None,
                    tick,
                    done: self.done,
                    size: self.shown.tree.size,
                },
            );
        });
        ui.painter().hline(
            row.rect.x_range(),
            row.rect.bottom() - 0.5,
            Stroke::new(1.0, self.palette.outline),
        );
        change
    }

    fn row(&self, ui: &mut Ui, index: usize) -> Option<Clicked> {
        let node = &self.shown.tree.nodes[index];
        let inside = &self.shown.tree.leaves[node.leaves.clone()];
        let (mut kept, mut done) = (0_usize, 0_u64);
        for &position in inside {
            let file = &self.files[position];
            kept += usize::from((self.options.wanted)(file));
            done = done.saturating_add(file.done.min(file.size));
        }
        let tick = Tick::of(kept, inside.len());
        let open = self.shown.open.contains(&index);
        let mut clicked = None;
        let response = plain_row(ui, self.options.row_height, |ui| {
            ui.spacing_mut().item_spacing.x = space::S;
            ui.add_space(f32::from(node.depth) * INDENT);
            if let Some(chevron) = self.gutter(ui)
                && node.folder
            {
                let icon = if open {
                    Icon::ChevronDown
                } else {
                    Icon::ChevronRight
                };
                icon.image(self.palette.dim, CHEVRON).paint_at(ui, chevron);
            }
            if let Some(wanted) = self.tick_box(ui, &node.path, tick, kept) {
                let files = inside.iter().map(|&position| &self.files[position]);
                clicked = Some(Clicked::Box(self.change(files, wanted)));
            }
            self.cells(
                ui,
                &Line {
                    text: &node.name,
                    hover: Some(&node.path),
                    tick,
                    done,
                    size: node.size,
                },
            );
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

    /// What the box of `what` was set to, when it was clicked.
    fn tick_box(&self, ui: &mut Ui, what: &str, tick: Tick, kept: usize) -> Option<bool> {
        let locked = self.options.keep_one && tick == Tick::All && kept == self.wanted;
        let mut checked = tick == Tick::All;
        ui.visuals_mut().widgets.inactive.bg_stroke = Stroke::new(1.0, self.palette.dim);
        let mixed = tick == Tick::Some;
        let response = ui.add_enabled(
            !locked,
            Checkbox::without_text(&mut checked).indeterminate(mixed),
        );
        response.widget_info(|| {
            let label = format!("{} {what}", self.options.verb);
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

    fn cells(&self, ui: &mut Ui, line: &Line<'_>) {
        let palette = self.palette;
        let height = self.options.row_height;
        let color = if line.tick == Tick::None {
            palette.dim
        } else {
            palette.text
        };
        let percent_width = if self.options.progress {
            PERCENT_WIDTH + space::S
        } else {
            0.0
        };
        // The scroll bar floats over the right end of the rows.
        let scroll = &ui.spacing().scroll;
        let bar = scroll.floating_width + scroll.bar_outer_margin;
        let name_width =
            (ui.available_width() - percent_width - SIZE_WIDTH - space::S - bar).max(size::ICON);
        row_cell(ui, Vec2::new(name_width, height), Align::Min, |ui| {
            let name = RichText::new(line.text).font(theme::body()).color(color);
            let label = ui.add(Label::new(name).truncate().selectable(false));
            if let Some(hover) = line.hover {
                label.on_hover_text(hover);
            }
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
            figure(ui, PERCENT_WIDTH, percent(line.done, line.size));
        }
        figure(ui, SIZE_WIDTH, format::bytes(line.size));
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
/// again only when it or the file count changes.
pub fn show(
    ui: &mut Ui,
    salt: &str,
    key: &str,
    files: &[FileEntry],
    options: &Options<'_>,
) -> Option<Change> {
    let id = Id::new(("file-tree", salt));
    let built_for = Id::new((key, files.len()));
    let shown = Shown::load(ui, id, built_for, files);
    let (mut wanted, mut done) = (0_usize, 0_u64);
    for file in files {
        wanted += usize::from((options.wanted)(file));
        done = done.saturating_add(file.done.min(file.size));
    }
    let palette = theme::palette(ui.ctx());
    let rows = Rows {
        shown: &shown,
        files,
        options,
        palette: &palette,
        wanted,
        done,
    };
    let mut clicked = None;
    let all = ui
        .scope(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            let all = rows.summary(ui);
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
            all
        })
        .inner;
    if all.is_some() {
        return all;
    }
    match clicked? {
        Clicked::Box(change) => Some(change),
        Clicked::Fold(node) => {
            shown.fold(ui, id, node);
            None
        }
    }
}
