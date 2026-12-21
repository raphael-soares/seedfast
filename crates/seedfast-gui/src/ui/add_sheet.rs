//! The Add Torrent sheet: the link or file on top, where the torrent goes on
//! the left and what is inside it on the right.

use std::collections::BTreeSet;

use egui::{
    Align, Context, Id, Key, Label, Layout, Modifiers, RichText, Sense, Stroke, StrokeKind, Ui,
    UiBuilder, Vec2, WidgetInfo, WidgetType,
};
use seedfast_core::engine::{AddSource, FileEntry, Inspected};
use seedfast_core::magnet::info_hash_of_magnet;
use seedfast_core::model::CategoryNode;

use super::file_tree;
use super::tag_editor::{self, TagChange};
use super::widgets::{self, SheetAction, SheetButtons};
use super::{Action, AddAction, AddView, InspectState, ViewModel, format};
use crate::icons::Icon;
use crate::theme::{self, Palette, radius, size, space};

const TITLE: &str = "Add Torrent";
const SHEET_ID: &str = "add-torrent";
const SHEET_WIDTH: f32 = 860.0;
const OPTIONS_WIDTH: f32 = 300.0;
const FILES_HEIGHT: f32 = 264.0;
const FILE_ROW: f32 = 28.0;
const CAPTION_HEIGHT: f32 = 18.0;
const SPINNER: f32 = 16.0;
const UNCATEGORIZED: &str = "Uncategorized";
/// How many frames after it opens the sheet takes a paste for the answer to
/// its question about the clipboard: the answer comes with the next frame.
const PROBE_FRAMES: u64 = 1;

/// What the user has typed or ticked, kept while the sheet is open.
#[derive(Clone)]
struct Draft {
    link: String,
    /// The torrent `flipped` is about.
    source: Option<String>,
    /// `FileEntry::index` of every file whose tick differs from its `wanted`.
    flipped: BTreeSet<usize>,
    start: bool,
    focus_link: bool,
    /// The frame that drew the sheet last; a gap means it opened again.
    frame: u64,
    probe_until: Option<u64>,
}

impl Draft {
    /// A sheet that opens empty asks for the clipboard, in case a magnet
    /// waits there; the answer comes as a paste.
    fn opened(ctx: &Context, add: &AddView, frame: u64) -> Self {
        let empty = add.source.is_none() && add.inspect.is_none();
        if empty {
            ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaste);
            ctx.request_repaint();
        }
        Self {
            link: String::new(),
            source: None,
            flipped: BTreeSet::new(),
            start: true,
            focus_link: empty,
            frame,
            probe_until: empty.then_some(frame + PROBE_FRAMES),
        }
    }

    /// The clipboard's answer when it is a magnet. It never reaches the
    /// field: whatever else was copied is not typed into it.
    fn clipboard_magnet(&mut self, ctx: &Context) -> Option<String> {
        if self.frame > self.probe_until? {
            self.probe_until = None;
            return None;
        }
        let pasted = ctx.input_mut(|input| {
            let is_paste = |event: &egui::Event| matches!(event, egui::Event::Paste(_));
            let at = input.events.iter().position(is_paste)?;
            match input.events.remove(at) {
                egui::Event::Paste(text) => Some(text),
                _ => None,
            }
        })?;
        self.probe_until = None;
        let text = pasted.trim();
        info_hash_of_magnet(text).map(|_| text.to_owned())
    }

    fn included(&self, file: &FileEntry) -> bool {
        file.wanted != self.flipped.contains(&file.index)
    }

    /// How many files stay ticked and their size.
    fn kept(&self, inspected: &Inspected) -> (usize, u64) {
        let kept = inspected.files.iter().filter(|file| self.included(file));
        kept.fold((0, 0), |(count, bytes), file| {
            (count + 1, bytes + file.size)
        })
    }
}

/// The torrent the files on screen belong to: none before a source.
fn source_key(add: &AddView) -> Option<&str> {
    add.source.as_ref().map(|_| add.hash.as_str())
}

/// What the link field says about the source.
fn source_text(add: &AddView) -> Option<&str> {
    match add.source.as_ref()? {
        AddSource::Magnet(link) => Some(link),
        AddSource::Bytes(_) => Some(&add.label),
    }
}

#[must_use]
pub fn show(ui: &mut Ui, vm: &ViewModel, add: &AddView) -> Vec<Action> {
    let ctx = ui.ctx().clone();
    let id = Id::new("seedfast-add-draft");
    let frame = ctx.cumulative_frame_nr();
    let mut draft = ctx
        .data_mut(|data| data.get_temp::<Draft>(id))
        .filter(|draft| draft.frame + 1 >= frame)
        .unwrap_or_else(|| Draft::opened(&ctx, add, frame));
    draft.frame = frame;
    let key = source_key(add);
    if draft.source.as_deref() != key {
        draft.source = key.map(str::to_owned);
        draft.flipped.clear();
        if let Some(text) = source_text(add) {
            text.clone_into(&mut draft.link);
        }
    }
    let mut actions = Vec::new();
    if let Some(magnet) = draft.clipboard_magnet(&ctx) {
        draft.link.clone_from(&magnet);
        emit(&mut actions, AddAction::Magnet(magnet));
    }

    let inspected = match &add.inspect {
        Some(InspectState::Ready(inspected)) => Some(inspected.as_ref()),
        _ => None,
    };
    let can_add = add.source.is_some() && inspected.is_none_or(|i| draft.kept(i).0 > 0);
    let mut buttons = SheetButtons::new("Add");
    buttons.primary_enabled = can_add;
    let chosen = widgets::sheet(&ctx, SHEET_ID, TITLE, SHEET_WIDTH, &buttons, |ui| {
        source_row(ui, add, &mut draft, &mut actions);
        if let (None, Some(InspectState::Failed(reason))) = (&add.source, &add.inspect) {
            widgets::inline_error(ui, reason);
        }
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = space::XL;
            let options_width = OPTIONS_WIDTH.min(ui.available_width() * 0.45);
            column(ui, options_width, |ui| {
                options(ui, vm, add, inspected, &mut draft, &mut actions);
            });
            let rest = ui.available_width();
            column(ui, rest, |ui| contents(ui, add, inspected, &mut draft));
        });
    });
    let finished = match chosen {
        Some(SheetAction::Cancel) => {
            emit(&mut actions, AddAction::Cancel);
            true
        }
        Some(SheetAction::Primary) if can_add => {
            let only_files = inspected.map(|inspected| {
                let kept = inspected.files.iter().filter(|file| draft.included(file));
                kept.map(|file| file.index).collect()
            });
            emit(
                &mut actions,
                AddAction::Confirm {
                    only_files,
                    stopped: !draft.start,
                },
            );
            true
        }
        _ => false,
    };
    ctx.data_mut(|data| {
        if finished {
            data.remove::<Draft>(id);
        } else {
            data.insert_temp(id, draft);
        }
    });
    actions
}

fn emit(actions: &mut Vec<Action>, action: AddAction) {
    actions.push(Action::Add(action));
}

fn column(ui: &mut Ui, width: f32, content: impl FnOnce(&mut Ui)) {
    ui.allocate_ui_with_layout(Vec2::new(width, 0.0), Layout::top_down(Align::Min), |ui| {
        ui.set_width(width);
        ui.spacing_mut().item_spacing.x = space::S;
        content(ui);
    });
}

fn heading(ui: &mut Ui, text: &str) {
    let palette = theme::palette(ui.ctx());
    ui.add(
        Label::new(
            RichText::new(text)
                .font(theme::headline())
                .color(palette.text),
        )
        .truncate(),
    );
}

fn section(ui: &mut Ui, title: &str, content: impl FnOnce(&mut Ui)) {
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = space::XS;
        heading(ui, title);
        content(ui);
    });
}

/// One line of small text that takes its room whether or not it has
/// something to say, so that nothing below it moves.
fn caption_row(ui: &mut Ui, content: impl FnOnce(&mut Ui)) {
    ui.allocate_ui_with_layout(
        Vec2::new(ui.available_width(), CAPTION_HEIGHT),
        Layout::left_to_right(Align::Center),
        content,
    );
}

fn caption(ui: &mut Ui, text: &str, color: egui::Color32) {
    ui.label(RichText::new(text).font(theme::callout()).color(color));
}

/// The link field takes a magnet as soon as its text is one. Enter sends
/// anything else, to be told why it is refused, and never adds the torrent.
fn source_row(ui: &mut Ui, add: &AddView, draft: &mut Draft, actions: &mut Vec<Action>) {
    ui.allocate_ui_with_layout(
        Vec2::new(ui.available_width(), size::CONTROL_HEIGHT),
        Layout::right_to_left(Align::Center),
        |ui| {
            if widgets::secondary_button(ui, "Choose File\u{2026}").clicked() {
                emit(actions, AddAction::PickFile);
            }
            let field =
                widgets::filling_field(ui, "Magnet link", &mut draft.link, "magnet:?xt=urn:btih:");
            if std::mem::take(&mut draft.focus_link) {
                field.request_focus();
            }
            let entered = field.lost_focus()
                && ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Enter));
            let text = draft.link.trim();
            let another = field.changed()
                && info_hash_of_magnet(text).is_some_and(|hash| draft.source != Some(hash));
            let refused = entered && add.source.is_none() && !text.is_empty();
            if another || refused {
                emit(actions, AddAction::Magnet(text.to_owned()));
            } else if field.lost_focus()
                && let Some(text) = source_text(add)
            {
                text.clone_into(&mut draft.link);
            }
        },
    );
}

fn options(
    ui: &mut Ui,
    vm: &ViewModel,
    add: &AddView,
    inspected: Option<&Inspected>,
    draft: &mut Draft,
    actions: &mut Vec<Action>,
) {
    section(ui, "Category", |ui| category_combo(ui, vm, add, actions));
    section(ui, "Save to", |ui| {
        save_to(ui, vm, add, actions);
        let needed = inspected.map(|inspected| draft.kept(inspected).1);
        room(ui, add.free, needed);
    });
    section(ui, "Tags", |ui| tags(ui, vm, add, actions));
    widgets::switch(ui, &mut draft.start, "Start right away");
}

fn flatten<'a>(nodes: &'a [CategoryNode], paths: &mut Vec<&'a str>) {
    for node in nodes {
        paths.push(&node.path);
        flatten(&node.children, paths);
    }
}

fn category_combo(ui: &mut Ui, vm: &ViewModel, add: &AddView, actions: &mut Vec<Action>) {
    let mut paths = vec![""];
    if let Some(snapshot) = &vm.snapshot {
        flatten(&snapshot.categories, &mut paths);
    }
    if !paths.contains(&add.category.as_str()) {
        paths.push(&add.category);
    }
    let shown = if add.category.is_empty() {
        UNCATEGORIZED
    } else {
        add.category.as_str()
    };
    let combo = egui::ComboBox::from_id_salt("add-category")
        .selected_text(shown)
        .width(ui.available_width())
        .show_ui(ui, |ui| {
            for path in paths {
                let label = if path.is_empty() { UNCATEGORIZED } else { path };
                let selected = path == add.category;
                if ui.selectable_label(selected, label).clicked() && !selected {
                    emit(actions, AddAction::SetCategory(path.to_owned()));
                }
            }
        });
    combo.response.widget_info(|| {
        let mut info = WidgetInfo::new(WidgetType::ComboBox);
        info.label = Some("Category".to_owned());
        info.current_text_value = Some(shown.to_owned());
        info
    });
}

fn save_to(ui: &mut Ui, vm: &ViewModel, add: &AddView, actions: &mut Vec<Action>) {
    let palette = theme::palette(ui.ctx());
    let folder = add.folder(vm.snapshot.as_deref());
    let folder = folder.map(|folder| format::folder(folder, &vm.home));
    ui.allocate_ui_with_layout(
        Vec2::new(ui.available_width(), size::CONTROL_HEIGHT),
        Layout::right_to_left(Align::Center),
        |ui| {
            if add.save_path.is_some()
                && widgets::icon_button(ui, Icon::RotateCcw, "Use category folder").clicked()
            {
                emit(actions, AddAction::ClearSavePath);
            }
            if widgets::secondary_button(ui, "Choose\u{2026}").clicked() {
                emit(actions, AddAction::PickSavePath);
            }
            let Some(folder) = folder else {
                return;
            };
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                let text = RichText::new(&folder)
                    .font(theme::body())
                    .color(palette.text);
                ui.add(Label::new(text).truncate()).on_hover_text(&folder);
            });
        },
    );
}

/// The room on the folder's disk and what the ticked files take of it.
fn room(ui: &mut Ui, free: Option<u64>, needed: Option<u64>) {
    let palette = theme::palette(ui.ctx());
    caption_row(ui, |ui| {
        if let Some(free) = free {
            caption(ui, &format::free(free), palette.secondary);
        }
        if let Some(needed) = needed {
            let fits = free.is_none_or(|free| needed <= free);
            let color = if fits {
                palette.secondary
            } else {
                palette.warning
            };
            caption(ui, &format!("{} needed", format::bytes(needed)), color);
        }
    });
}

fn tags(ui: &mut Ui, vm: &ViewModel, add: &AddView, actions: &mut Vec<Action>) {
    let known = vm.snapshot.as_deref().map(|all| all.tags.as_slice());
    let change = ui
        .horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::splat(space::XS);
            tag_editor::show(ui, "add-tags", &add.tags, known.unwrap_or_default())
        })
        .inner;
    match change {
        Some(TagChange::Add(tag)) => emit(actions, AddAction::AddTag(tag)),
        Some(TagChange::Remove(tag)) => emit(actions, AddAction::RemoveTag(tag)),
        None => {}
    }
}

fn contents(ui: &mut Ui, add: &AddView, inspected: Option<&Inspected>, draft: &mut Draft) {
    let palette = theme::palette(ui.ctx());
    let name = match (inspected, &add.source) {
        (Some(inspected), _) => inspected.name.as_str(),
        (None, Some(_)) if !add.label.is_empty() => add.label.as_str(),
        (None, Some(_)) => "Magnet link",
        (None, None) => "Files",
    };
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = space::XS;
        heading(ui, name);
        caption_row(ui, |ui| {
            let Some(inspected) = inspected else {
                return;
            };
            let (count, bytes) = draft.kept(inspected);
            if count == 0 {
                caption(ui, "Keep at least one file.", palette.warning);
            } else {
                let total = inspected.files.len();
                let size = format::bytes(bytes);
                let summary = format!("{count} of {total} files, {size}");
                caption(ui, &summary, palette.secondary);
            }
        });
    });
    files_box(ui, &palette, |ui| match (&add.source, &add.inspect) {
        (None, _) => notice(
            ui,
            false,
            "Paste a magnet link or choose a .torrent file.",
            None,
        ),
        (Some(_), Some(InspectState::Ready(inspected))) => files(ui, inspected, draft),
        (Some(_), Some(InspectState::Failed(reason))) => {
            ui.add_space(space::M);
            ui.horizontal(|ui| {
                ui.add_space(space::M);
                widgets::inline_error(ui, reason);
            });
        }
        (Some(_), Some(InspectState::Fetching) | None) => notice(
            ui,
            true,
            "Fetching the file list\u{2026}",
            Some("You can add it now: every file downloads."),
        ),
    });
}

/// A box of fixed height: the sheet keeps its size when the files arrive.
fn files_box(ui: &mut Ui, palette: &Palette, content: impl FnOnce(&mut Ui)) {
    let size = Vec2::new(ui.available_width(), FILES_HEIGHT);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    ui.painter().rect(
        rect,
        radius::CARD,
        palette.panel,
        Stroke::new(1.0, palette.outline),
        StrokeKind::Inside,
    );
    let inner = rect.shrink2(Vec2::new(1.0, space::XS));
    let mut child = ui.new_child(
        UiBuilder::new()
            .max_rect(inner)
            .layout(Layout::top_down(Align::Min)),
    );
    child.set_clip_rect(inner.intersect(ui.clip_rect()));
    content(&mut child);
}

/// Words in the middle of the files box, while it has no files to show.
fn notice(ui: &mut Ui, spinner: bool, title: &str, detail: Option<&str>) {
    let palette = theme::palette(ui.ctx());
    let mut height = CAPTION_HEIGHT;
    if spinner {
        height += SPINNER + space::S;
    }
    if detail.is_some() {
        height += CAPTION_HEIGHT + space::XS;
    }
    ui.add_space(((ui.available_height() - height) / 2.0).max(0.0));
    ui.vertical_centered(|ui| {
        if spinner {
            ui.add(egui::Spinner::new().size(SPINNER).color(palette.dim));
            ui.add_space(space::S - ui.spacing().item_spacing.y);
        }
        ui.spacing_mut().item_spacing.y = space::XS;
        ui.label(
            RichText::new(title)
                .font(theme::body())
                .color(palette.secondary),
        );
        if let Some(detail) = detail {
            caption(ui, detail, palette.dim);
        }
    });
}

fn files(ui: &mut Ui, inspected: &Inspected, draft: &mut Draft) {
    let options = file_tree::Options {
        verb: "Download",
        progress: false,
        wanted: &|file: &FileEntry| draft.included(file),
        keep_one: false,
        row_height: FILE_ROW,
    };
    let change = file_tree::show(
        ui,
        "add-files",
        &inspected.hash,
        &inspected.name,
        &inspected.files,
        &options,
    );
    for index in change.map(|change| change.indices).unwrap_or_default() {
        if !draft.flipped.remove(&index) {
            draft.flipped.insert(index);
        }
    }
}
