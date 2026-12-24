//! The merge request toasts raised while the window is inactive. Nothing else tells of them (no
//! taskbar flash), so they don't hide on time: they stay until shortly after the window is
//! active again.

use std::time::Duration;

use gpui_kit::component::WindowExt;
use gpui_kit::component::notification::Notification;
use gpui_kit::{Context, ElementId, Task, Window};

use super::{MergeRequestAlert, WorkspaceView};

/// How long these toasts stay once the window is active: longer than the 5 seconds of other
/// toasts, as hovering doesn't pause it.
const HIDE_DELAY: Duration = Duration::from_secs(10);

#[derive(Default)]
pub(super) struct BackgroundToasts {
    /// The toasts still up that were raised while the window was inactive.
    ids: Vec<ElementId>,
    /// Closes them after [`HIDE_DELAY`]; runs only while some are up and the window is active.
    hide: Option<Task<()>>,
}

impl BackgroundToasts {
    /// Toast `id` closed or is replaced: with none left, nothing waits to hide them.
    fn forget(&mut self, id: &ElementId) {
        self.ids.retain(|known| known != id);
        if self.ids.is_empty() {
            self.hide = None;
        }
    }
}

impl WorkspaceView {
    /// `toast`, about to be pushed as `id` (replacing the one up): while the window is inactive
    /// it won't hide until [`HIDE_DELAY`] after the window is active again.
    pub(super) fn keep_toast_while_inactive(
        &mut self,
        toast: Notification,
        id: ElementId,
        window: &Window,
        cx: &Context<Self>,
    ) -> Notification {
        self.merge_requests.background_toasts.forget(&id);
        if window.is_window_active() {
            return toast;
        }
        self.merge_requests.background_toasts.ids.push(id.clone());
        let workspace = cx.entity().downgrade();
        // Not called for a toast replaced by a newer one with its id, so it can't forget that one.
        toast.autohide(false).on_close(move |_, cx| {
            let _ = workspace.update(cx, |workspace, _| {
                workspace.merge_requests.background_toasts.forget(&id);
            });
        })
    }

    /// The window became active or inactive: start counting down to hiding the toasts raised
    /// while it was inactive, or stop until the next time.
    pub(super) fn follow_window_activation(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let toasts = &mut self.merge_requests.background_toasts;
        toasts.hide = None;
        if toasts.ids.is_empty() || !window.is_window_active() {
            return;
        }
        toasts.hide = Some(cx.spawn_in(window, async move |workspace, cx| {
            cx.background_executor().timer(HIDE_DELAY).await;
            let _ = workspace.update_in(cx, |workspace, window, cx| {
                workspace.hide_background_toasts(window, cx);
            });
        }));
    }

    fn hide_background_toasts(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for id in std::mem::take(&mut self.merge_requests.background_toasts.ids) {
            window.remove_notification1::<MergeRequestAlert>(id, cx);
        }
    }
}

#[cfg(test)]
mod tests;
