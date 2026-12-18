//! The question before torrents are deleted.

use egui::Id;

use super::widgets::{AlertButton, alert, switch};
use super::{Action, ViewModel};

pub const ALSO_FILES: &str = "Also delete the files";
pub const DELETE: &str = "Delete";
pub const CANCEL: &str = "Cancel";

#[must_use]
pub fn show(ui: &mut egui::Ui, vm: &ViewModel, hashes: &[String]) -> Vec<Action> {
    let title = match hashes {
        [hash] => format!(
            "Delete {}?",
            vm.torrent(hash).map_or("this torrent", |t| t.name.as_str())
        ),
        _ => format!("Delete {} torrents?", hashes.len()),
    };
    let text = "The torrents leave the list and stop sharing. Their files stay on disk unless you also delete them.";
    let ctx = ui.ctx().clone();
    let id = Id::new(("seedfast-delete-files", hashes));
    let mut with_files = ctx.data(|data| data.get_temp::<bool>(id)).unwrap_or(false);
    let chosen = alert(
        &ctx,
        "delete",
        &title,
        text,
        &[
            AlertButton::cancel(CANCEL),
            AlertButton::destructive(DELETE),
        ],
        |ui| {
            switch(ui, &mut with_files, ALSO_FILES);
        },
    );
    match chosen {
        Some(0) => {
            ctx.data_mut(|data| data.remove::<bool>(id));
            vec![Action::CancelDelete]
        }
        Some(_) => {
            ctx.data_mut(|data| data.remove::<bool>(id));
            vec![Action::ConfirmDelete { with_files }]
        }
        None => {
            ctx.data_mut(|data| data.insert_temp(id, with_files));
            Vec::new()
        }
    }
}
