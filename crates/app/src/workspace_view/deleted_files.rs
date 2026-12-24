//! Closes the file viewers of files deleted from the file explorer.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use gpui_kit::component::WindowExt;
use gpui_kit::component::notification::Notification;
use gpui_kit::{App, Context, Entity, Window};
use workspace_model::file_tree::entry_name;

use super::WorkspaceView;
use crate::file_explorer::GoneEntry;
use crate::file_viewer::FileViewer;

#[cfg(test)]
pub(super) mod tests;

impl WorkspaceView {
    /// Close every tab's viewer showing a file that went with `entry`, without asking about
    /// unsaved edits: a toast per file says they are lost. The keyboard goes to the terminal
    /// only when the viewer in sight closed and nothing else is using it.
    pub(super) fn close_deleted_viewers(
        &mut self,
        entry: &GoneEntry,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let viewers = self.viewers_of_deleted(entry, cx);
        if viewers.is_empty() {
            return;
        }
        let in_sight = self.active_viewer(cx);
        let lost: BTreeSet<PathBuf> = viewers
            .iter()
            .filter_map(|viewer| viewer.update(cx, |viewer, cx| viewer.close_deleted(window, cx)))
            .collect();
        for file in &lost {
            warn_of_lost_edits(file, window, cx);
        }
        let closed_in_sight = in_sight.is_some_and(|viewer| viewers.contains(&viewer));
        if closed_in_sight && !self.keyboard_is_taken(window, cx) {
            self.focus_active(window, cx);
        }
        cx.notify();
    }

    /// Whether a dialog, a name being typed or the tab search field holds the keyboard. Leaving
    /// a name editor would apply the name typed so far.
    fn keyboard_is_taken(&self, window: &mut Window, cx: &mut App) -> bool {
        window.has_active_dialog(cx)
            || self.renaming.is_some()
            || self.explorer.read(cx).is_naming()
            || self.search.has_focus(window, cx)
    }

    fn viewers_of_deleted(&self, entry: &GoneEntry, cx: &App) -> Vec<Entity<FileViewer>> {
        self.tabs
            .iter()
            .filter_map(|tab| Some(tab.viewer.as_ref()?.view.clone()))
            .filter(|viewer| viewer.read(cx).path().is_some_and(|file| entry.held(file)))
            .collect()
    }
}

fn warn_of_lost_edits(file: &Path, window: &mut Window, cx: &mut App) {
    let message = format!(
        "\"{}\" was deleted: its unsaved edits are lost.",
        entry_name(file)
    );
    window.push_notification(Notification::warning(message), cx);
}
