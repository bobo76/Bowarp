//! The merge request toasts and system notifications raised while the window is inactive. Nothing
//! flashes for them, so the toasts don't hide on time: they stay until shortly after the window is
//! active again, and the system notifications are withdrawn then too (not on Linux, which can't).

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
    /// The toasts and system notifications raised while the window was inactive; a toast closed
    /// since is gone from it. Each with the number it was raised as.
    ids: Vec<(ElementId, u64)>,
    /// How many were raised so far.
    raised: u64,
    /// Closes them after [`HIDE_DELAY`]; runs only while some are up and the window is active.
    hide: Option<Task<()>>,
}

impl BackgroundToasts {
    /// Keep `id`, in place of an older one; gives the number it is raised as.
    fn track(&mut self, id: ElementId) -> u64 {
        self.forget(&id);
        self.raised += 1;
        self.ids.push((id, self.raised));
        self.raised
    }

    /// `id` is replaced.
    fn forget(&mut self, id: &ElementId) {
        self.retain(|(known, _)| known != id);
    }

    /// The toast raised as `number` closed; a newer notification with its id stays.
    fn forget_closed(&mut self, number: u64) {
        self.retain(|(_, known)| *known != number);
    }

    /// With none left, nothing waits to hide them.
    fn retain(&mut self, keep: impl Fn(&(ElementId, u64)) -> bool) {
        self.ids.retain(keep);
        if self.ids.is_empty() {
            self.hide = None;
        }
    }
}

impl WorkspaceView {
    /// End the toast or system notification `id`, raised while the window is inactive,
    /// [`HIDE_DELAY`] after the window is active again.
    pub(super) fn hide_once_back(&mut self, id: ElementId) {
        self.merge_requests.background_toasts.track(id);
    }

    /// `toast`, about to be pushed as `id` (replacing the one up): while the window is inactive
    /// it won't hide until [`HIDE_DELAY`] after the window is active again.
    pub(super) fn keep_toast_while_inactive(
        &mut self,
        toast: Notification,
        id: ElementId,
        window: &Window,
        cx: &Context<Self>,
    ) -> Notification {
        if window.is_window_active() {
            self.merge_requests.background_toasts.forget(&id);
            return toast;
        }
        let number = self.merge_requests.background_toasts.track(id);
        let workspace = cx.entity().downgrade();
        // Not called for a toast replaced by a newer one with its id, but called for one a system
        // notification alone took over from.
        toast.autohide(false).on_close(move |_, cx| {
            let _ = workspace.update(cx, |workspace, _| {
                workspace
                    .merge_requests
                    .background_toasts
                    .forget_closed(number);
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
        for (id, _) in std::mem::take(&mut self.merge_requests.background_toasts.ids) {
            window.remove_notification1::<MergeRequestAlert>(id, cx);
        }
    }
}

#[cfg(test)]
mod tests;
