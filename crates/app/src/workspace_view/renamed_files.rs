//! Keeps the file viewers on the files renamed from the file explorer.

use gpui_kit::{Context, Window};

use super::WorkspaceView;
use crate::renames::RenamedEntry;

#[cfg(test)]
mod tests;

impl WorkspaceView {
    /// Every tab's viewer showing a file renamed with `entry` shows it at its new path, unsaved
    /// edits included: saving at the old one would bring the old file back.
    pub(super) fn follow_renamed_viewers(
        &mut self,
        entry: &RenamedEntry,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        for viewer in self.tabs.iter().filter_map(|tab| tab.viewer.as_ref()) {
            viewer.view.update(cx, |viewer, cx| {
                if let Some(path) = viewer.path().and_then(|file| entry.new_path(file)) {
                    viewer.follow_rename(path, window, cx);
                }
            });
        }
    }
}
