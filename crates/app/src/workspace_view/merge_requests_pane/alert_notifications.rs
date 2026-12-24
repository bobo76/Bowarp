//! Tells of the poller's new merge request alerts and reminders: as in-app toasts, and as system
//! notifications while the window is inactive, each behind its own switch. Neither asks for the
//! window's attention (no taskbar flash).

use gpui_kit::component::WindowExt;
use gpui_kit::component::notification::{Notification, NotificationDelivery};
use gpui_kit::{Context, ElementId, Window};
use workspace_model::ToastKind;
use workspace_model::gitlab::alert_notice::{self, AlertNotice};

use super::toast_run::with_run_button;
use super::{MergeRequestAlert, SUMMARY_ID, WorkspaceView, alert_id};
use crate::{merge_request_poller, settings_file};

impl WorkspaceView {
    /// Tell of the poller's new alerts and reminders; not while the page shows in the active
    /// window or with both switches off (held back for good).
    pub(super) fn show_merge_request_alerts(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (polls, alerts) = merge_request_poller::alerts(cx);
        if polls == self.merge_requests.alerts_seen {
            return;
        }
        self.merge_requests.alerts_seen = polls;
        if self.merge_requests.shown && window.is_window_active() {
            return;
        }
        for notice in alert_notice::notices(&alerts) {
            self.show_alert_notice(&notice, window, cx);
        }
    }

    /// Show `notice` where the switches and the window's state say, in place of an older one of
    /// its merge request.
    pub(super) fn show_alert_notice(
        &mut self,
        notice: &AlertNotice,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let switches = settings_file::notifications(cx);
        let toasts = switches.shows(ToastKind::MergeRequestAlert);
        let goes_to_system =
            switches.sends_merge_requests_to_system() && !window.is_window_active();
        if !toasts && !goes_to_system {
            return;
        }
        // A toast alone would replace the older toast but leave its system notification.
        window.remove_notification1::<MergeRequestAlert>(notice_id(notice), cx);
        // Before the toast, whose closing must end the wait to hide the two.
        if goes_to_system {
            self.push_system_alert(notice, window, cx);
        }
        if toasts {
            self.push_alert_toast(notice, window, cx);
        }
    }

    fn push_alert_toast(
        &mut self,
        notice: &AlertNotice,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let toast = alert_notification(notice, notice.text.clone(), cx)
            .delivery(NotificationDelivery::InApp);
        // Before the next line: the button leaves the toast hiding on time.
        let toast = with_run_button(toast, notice.key, cx);
        let toast = self.keep_toast_while_inactive(toast, notice_id(notice), window, cx);
        window.push_notification(toast, cx);
    }

    /// Pushed apart from the toast, as its text can differ; sharing its id links the two, so
    /// closing or clicking one ends the other.
    fn push_system_alert(
        &mut self,
        notice: &AlertNotice,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.hide_once_back(notice_id(notice));
        let notification = alert_notification(notice, system_text(notice), cx).system();
        window.push_notification(notification, cx);
    }
}

/// `notice` saying `text`, its click showing the page with its merge request selected.
fn alert_notification(
    notice: &AlertNotice,
    text: String,
    cx: &Context<WorkspaceView>,
) -> Notification {
    let workspace = cx.entity().downgrade();
    let key = notice.key;
    let mut notification = Notification::info(text)
        .id1::<MergeRequestAlert>(notice_id(notice))
        .on_click(move |_, window, cx| {
            let _ = workspace.update(cx, |workspace, cx| {
                workspace.show_merge_request(key, window, cx);
            });
        });
    if let Some(title) = &notice.title {
        notification = notification.title(title.clone());
    }
    notification
}

fn notice_id(notice: &AlertNotice) -> ElementId {
    notice.key.map_or(SUMMARY_ID.into(), alert_id)
}

/// The system notification's text: Linux desktops may read it as markup.
fn system_text(notice: &AlertNotice) -> String {
    if cfg!(any(windows, target_os = "macos")) {
        return notice.text.clone();
    }
    notice.markup_text()
}

#[cfg(test)]
mod tests;
