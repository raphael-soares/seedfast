//! A torrent's tags as chips: an x takes one off, and a + offers the tags
//! already in use and a field for a new one.

use egui::{Direction, Id, Key, Modifiers, Ui};

use super::menu::{self, Tone};
use super::widgets::{icon_button, inline_field, removable_chip};
use crate::icons::Icon;
use crate::theme;

const NEW_TAG_WIDTH: f32 = 180.0;

/// The tooltip and accessible name of the + button.
pub const ADD_TAG: &str = "Add Tag";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TagChange {
    Add(String),
    Remove(String),
}

/// Draws `tags` and then the +, in reading order whichever way `ui` lays
/// out. `known` is every tag in use; `salt` tells two editors on screen
/// apart.
pub fn show(ui: &mut Ui, salt: &str, tags: &[String], known: &[String]) -> Option<TagChange> {
    if ui.layout().main_dir() == Direction::RightToLeft {
        let added = add(ui, salt, tags, known);
        chips(ui, tags.iter().rev()).or(added)
    } else {
        let removed = chips(ui, tags.iter());
        removed.or(add(ui, salt, tags, known))
    }
}

/// The field for a tag not in use yet; the tag, once Enter confirms it. It
/// takes the Enter, which would otherwise reach the sheet's default button.
pub fn new_tag(ui: &mut Ui, id: Id) -> Option<String> {
    let mut entry = ui
        .data(|data| data.get_temp::<String>(id))
        .unwrap_or_default();
    let field = inline_field(ui, "New tag", &mut entry, "New tag…", NEW_TAG_WIDTH);
    let submitted =
        field.lost_focus() && ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Enter));
    let tag = entry.trim().to_owned();
    if submitted && !tag.is_empty() {
        ui.data_mut(|data| data.remove::<String>(id));
        Some(tag)
    } else {
        ui.data_mut(|data| data.insert_temp(id, entry));
        None
    }
}

fn chips<'a>(ui: &mut Ui, tags: impl Iterator<Item = &'a String>) -> Option<TagChange> {
    let mut removed = None;
    for tag in tags {
        if removable_chip(ui, tag, &format!("Remove {tag}")) {
            removed = Some(TagChange::Remove(tag.clone()));
        }
    }
    removed
}

fn add(ui: &mut Ui, salt: &str, tags: &[String], known: &[String]) -> Option<TagChange> {
    let palette = theme::palette(ui.ctx());
    let button = icon_button(ui, Icon::Plus, ADD_TAG);
    let mut added = None;
    menu::popup_with_field(&button, &palette, |ui| {
        let mut offered = false;
        for tag in known.iter().filter(|tag| !tags.contains(tag)) {
            offered = true;
            if menu::item(ui, &palette, Icon::Tag, &format!("Add {tag}"), Tone::Normal) {
                added = Some(tag.clone());
                ui.close();
            }
        }
        if offered {
            ui.separator();
        }
        if let Some(tag) = new_tag(ui, Id::new(("new-tag", salt))) {
            added = Some(tag).filter(|tag| !tags.contains(tag));
            ui.close();
        }
    });
    added.map(TagChange::Add)
}
