//! The Add Torrent sheet: a magnet or a file first, then where the torrent
//! goes and which of its files to keep.

use std::collections::BTreeSet;

use egui::{Align, Context, Id, Key, Layout, RichText, Stroke, Ui, WidgetInfo, WidgetType};
use seedfast_core::engine::{FileEntry, Inspected};
use seedfast_core::model::CategoryNode;

use super::widgets::{self, SheetAction, SheetButtons};
use super::{Action, AddAction, AddView, InspectState, ViewModel, format};
use crate::icons::Icon;
use crate::theme::{self, Palette, size, space};

const TITLE: &str = "Add Torrent";
const SHEET_ID: &str = "add-torrent";
const UNCATEGORIZED: &str = "Uncategorized";
const FILE_ROW: f32 = 28.0;
const SIZE_WIDTH: f32 = 80.0;
const FILES_HEIGHT: f32 = 220.0;
const PATH_BUTTONS: f32 = 110.0;
const PATH_RESET: f32 = 32.0;

/// What the user has typed or ticked, kept while the sheet is open.
#[derive(Clone)]
struct Draft {
    magnet: String,
    /// `FileEntry::index` of every file whose tick differs from its `wanted`.
    flipped: BTreeSet<usize>,
    start: bool,
    focused: bool,
}

impl Default for Draft {
    fn default() -> Self {
        Self {
            magnet: String::new(),
            flipped: BTreeSet::new(),
            start: true,
            focused: false,
        }
    }
}

fn draft_id(source: Option<&str>) -> Id {
    Id::new(("seedfast-add-draft", source))
}

/// What the draft belongs to: nothing before a source, then the torrent.
fn source_key(add: &AddView) -> Option<String> {
    let source = add.source.as_ref()?;
    Some(match &add.inspect {
        Some(InspectState::Ready(inspected)) => inspected.hash.clone(),
        _ => source.info_hash().unwrap_or_default(),
    })
}

#[must_use]
pub fn show(ui: &mut Ui, vm: &ViewModel, add: &AddView) -> Vec<Action> {
    let ctx = ui.ctx().clone();
    let key = source_key(add);
    let id = draft_id(key.as_deref());
    if key.is_some() {
        ctx.data_mut(|data| data.remove_temp::<Draft>(draft_id(None)));
    }
    let mut draft = ctx
        .data_mut(|data| data.get_temp::<Draft>(id))
        .unwrap_or_default();
    let mut actions = Vec::new();
    let finished = if add.source.is_none() {
        pick_source(&ctx, add, &mut draft, &mut actions)
    } else {
        review(&ctx, vm, add, &mut draft, &mut actions)
    };
    ctx.data_mut(|data| {
        if finished {
            data.remove_temp::<Draft>(id);
            data.remove_temp::<Draft>(draft_id(None));
        } else {
            data.insert_temp(id, draft);
        }
    });
    actions
}

fn emit(actions: &mut Vec<Action>, action: AddAction) {
    actions.push(Action::Add(action));
}

/// The first step. True when the sheet is done.
fn pick_source(ctx: &Context, add: &AddView, draft: &mut Draft, actions: &mut Vec<Action>) -> bool {
    let mut buttons = SheetButtons::new("Add Magnet");
    buttons.primary_enabled = !draft.magnet.trim().is_empty();
    let mut committed = false;
    let mut pick_file = false;
    let chosen = widgets::sheet(ctx, SHEET_ID, TITLE, &buttons, |ui| {
        let palette = theme::palette(ui.ctx());
        let field =
            widgets::text_field(ui, "Magnet link", &mut draft.magnet, "magnet:?xt=urn:btih:");
        if !draft.focused {
            field.request_focus();
            draft.focused = true;
        }
        committed = field.lost_focus() && ui.input(|input| input.key_pressed(Key::Enter));
        if let Some(InspectState::Failed(reason)) = &add.inspect {
            widgets::inline_error(ui, reason);
        }
        ui.horizontal(|ui| {
            pick_file = widgets::secondary_button(ui, "Choose File\u{2026}").clicked();
            ui.label(
                RichText::new("or drop a .torrent file on the window")
                    .font(theme::callout())
                    .color(palette.secondary),
            );
        });
    });
    if pick_file {
        emit(actions, AddAction::PickFile);
    }
    let committed = committed || chosen == Some(SheetAction::Primary);
    if committed && !draft.magnet.trim().is_empty() {
        emit(actions, AddAction::Magnet(draft.magnet.trim().to_owned()));
    }
    if chosen == Some(SheetAction::Cancel) {
        emit(actions, AddAction::Cancel);
        return true;
    }
    false
}

/// The second step. True when the sheet is done.
fn review(
    ctx: &Context,
    vm: &ViewModel,
    add: &AddView,
    draft: &mut Draft,
    actions: &mut Vec<Action>,
) -> bool {
    let inspected = match &add.inspect {
        Some(InspectState::Ready(inspected)) => Some(inspected.as_ref()),
        _ => None,
    };
    let mut buttons = SheetButtons::new("Add");
    buttons.primary_enabled = inspected.is_none_or(|i| kept(i, draft) > 0);
    let name = match inspected {
        Some(inspected) => inspected.name.as_str(),
        None if !add.label.is_empty() => add.label.as_str(),
        None => "Magnet link",
    };
    let chosen = widgets::sheet_with_header(
        ctx,
        SHEET_ID,
        TITLE,
        &buttons,
        |ui| {
            let palette = theme::palette(ui.ctx());
            ui.add(
                egui::Label::new(
                    RichText::new(name)
                        .font(theme::headline())
                        .color(palette.secondary),
                )
                .truncate(),
            );
        },
        |ui| {
            category_row(ui, vm, add, actions);
            save_path_row(ui, add, actions);
            files_section(ui, add, draft);
            widgets::switch(ui, &mut draft.start, "Start right away");
        },
    );
    match chosen {
        Some(SheetAction::Cancel) => {
            emit(actions, AddAction::Cancel);
            true
        }
        Some(SheetAction::Primary) if inspected.is_none_or(|i| kept(i, draft) > 0) => {
            emit(
                actions,
                AddAction::Confirm {
                    only_files: only_files(inspected, draft),
                    stopped: !draft.start,
                },
            );
            true
        }
        _ => false,
    }
}

fn included(file: &FileEntry, draft: &Draft) -> bool {
    file.wanted != draft.flipped.contains(&file.index)
}

fn flip_where(inspected: &Inspected, flip: impl Fn(&FileEntry) -> bool) -> BTreeSet<usize> {
    inspected
        .files
        .iter()
        .filter(|file| flip(file))
        .map(|file| file.index)
        .collect()
}

fn kept(inspected: &Inspected, draft: &Draft) -> usize {
    inspected
        .files
        .iter()
        .filter(|file| included(file, draft))
        .count()
}

/// The files left ticked; `None` while the files are not known yet.
fn only_files(inspected: Option<&Inspected>, draft: &Draft) -> Option<Vec<usize>> {
    let keep = inspected?
        .files
        .iter()
        .filter(|file| included(file, draft))
        .map(|file| file.index)
        .collect();
    Some(keep)
}

fn heading(ui: &mut Ui, text: &str) {
    let palette = theme::palette(ui.ctx());
    ui.label(
        RichText::new(text)
            .font(theme::headline())
            .color(palette.text),
    );
}

fn flatten<'a>(nodes: &'a [CategoryNode], paths: &mut Vec<&'a str>) {
    for node in nodes {
        paths.push(&node.path);
        flatten(&node.children, paths);
    }
}

fn category_row(ui: &mut Ui, vm: &ViewModel, add: &AddView, actions: &mut Vec<Action>) {
    heading(ui, "Category");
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

fn save_path_row(ui: &mut Ui, add: &AddView, actions: &mut Vec<Action>) {
    let palette = theme::palette(ui.ctx());
    heading(ui, "Save to");
    ui.horizontal(|ui| {
        let reserved = PATH_BUTTONS
            + if add.save_path.is_some() {
                PATH_RESET
            } else {
                0.0
            };
        let (text, color) = match &add.save_path {
            Some(path) => (path.display().to_string(), palette.text),
            None => ("Category folder".to_owned(), palette.secondary),
        };
        ui.allocate_ui_with_layout(
            egui::vec2(
                (ui.available_width() - reserved).max(0.0),
                size::CONTROL_HEIGHT,
            ),
            Layout::left_to_right(Align::Center),
            |ui| {
                ui.add(
                    egui::Label::new(RichText::new(text).font(theme::body()).color(color))
                        .truncate(),
                );
            },
        );
        if widgets::secondary_button(ui, "Choose\u{2026}").clicked() {
            emit(actions, AddAction::PickSavePath);
        }
        if add.save_path.is_some()
            && widgets::icon_button(ui, Icon::RotateCcw, "Use category folder").clicked()
        {
            emit(actions, AddAction::ClearSavePath);
        }
    });
}

fn files_section(ui: &mut Ui, add: &AddView, draft: &mut Draft) {
    let palette = theme::palette(ui.ctx());
    match &add.inspect {
        Some(InspectState::Ready(inspected)) => files(ui, &palette, inspected, draft),
        Some(InspectState::Failed(reason)) => {
            heading(ui, "Files");
            widgets::inline_error(ui, reason);
        }
        Some(InspectState::Fetching) | None => {
            heading(ui, "Files");
            ui.horizontal(|ui| {
                ui.add(egui::Spinner::new().size(14.0).color(palette.dim));
                ui.label(
                    RichText::new("Fetching files\u{2026}")
                        .font(theme::body())
                        .color(palette.secondary),
                );
            });
            ui.label(
                RichText::new("You can add it now: every file downloads.")
                    .font(theme::callout())
                    .color(palette.secondary),
            );
        }
    }
}

fn files(ui: &mut Ui, palette: &Palette, inspected: &Inspected, draft: &mut Draft) {
    ui.horizontal(|ui| {
        heading(ui, "Files");
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if widgets::secondary_button(ui, "Select None").clicked() {
                draft.flipped = flip_where(inspected, |file| file.wanted);
            }
            if widgets::secondary_button(ui, "Select All").clicked() {
                draft.flipped = flip_where(inspected, |file| !file.wanted);
            }
        });
    });
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        egui::ScrollArea::vertical()
            .id_salt("add-files")
            .max_height(FILES_HEIGHT)
            .auto_shrink([false, true])
            .show_rows(ui, FILE_ROW, inspected.files.len(), |ui, range| {
                for file in &inspected.files[range] {
                    file_row(ui, palette, file, draft);
                }
            });
    });
    let chosen = inspected.files.iter().filter(|file| included(file, draft));
    let (count, bytes) = chosen.fold((0_usize, 0_u64), |(count, bytes), file| {
        (count + 1, bytes + file.size)
    });
    let summary = if count == 0 {
        "Keep at least one file.".to_owned()
    } else {
        format!(
            "{count} of {} files, {} selected",
            inspected.files.len(),
            format::bytes(bytes)
        )
    };
    ui.label(
        RichText::new(summary)
            .font(theme::callout())
            .color(palette.secondary),
    );
}

fn file_row(ui: &mut Ui, palette: &Palette, file: &FileEntry, draft: &mut Draft) {
    let path = file.path.display().to_string();
    ui.allocate_ui_with_layout(
        egui::vec2(ui.available_width(), FILE_ROW),
        Layout::left_to_right(Align::Center),
        |ui| {
            let mut checked = included(file, draft);
            ui.visuals_mut().widgets.inactive.bg_stroke = Stroke::new(1.0, palette.dim);
            let response = ui.checkbox(&mut checked, "");
            response.widget_info(|| {
                WidgetInfo::selected(
                    WidgetType::Checkbox,
                    true,
                    checked,
                    format!("Include {path}"),
                )
            });
            if response.changed() && !draft.flipped.remove(&file.index) {
                draft.flipped.insert(file.index);
            }
            let name_width = (ui.available_width() - SIZE_WIDTH - space::S).max(0.0);
            ui.allocate_ui_with_layout(
                egui::vec2(name_width, FILE_ROW),
                Layout::left_to_right(Align::Center),
                |ui| {
                    ui.add(
                        egui::Label::new(
                            RichText::new(&path).font(theme::body()).color(palette.text),
                        )
                        .truncate(),
                    )
                    .on_hover_text(&path);
                },
            );
            ui.allocate_ui_with_layout(
                egui::vec2(SIZE_WIDTH, FILE_ROW),
                Layout::right_to_left(Align::Center),
                |ui| {
                    ui.label(
                        RichText::new(format::bytes(file.size))
                            .font(theme::callout())
                            .color(palette.secondary),
                    );
                },
            );
        },
    );
}
