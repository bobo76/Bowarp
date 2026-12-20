//! Snooze and Stop reminding (docs/ux-decisions.md "Merge Requests page", the Snooze entries),
//! offered on a row whose current state was reminded at least once: in its right-click menu
//! (a "Snooze" submenu, then "Stop reminding" or "Resume reminders"), and by the page keys S
//! (the presets as a menu at the selected row) and X (stop, or resume a stop). Snoozing or
//! stopping closes the merge request's toast; the poller keeps the choice
//! (`merge_request_poller::snooze`).

use gpui_kit::base::POPUP_PRIORITY;
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    AnyElement, App, Context, DismissEvent, Entity, FocusHandle, Focusable, InteractiveElement,
    IntoElement, ParentElement, Styled, Subscription, Window, anchored, deferred, div, px,
};
use workspace_model::gitlab::merge_requests::Sections;
use workspace_model::gitlab::reminder_hold::{ReminderHold, SNOOZE_PRESETS};
use workspace_model::gitlab::review_state::Key;

use super::MergeRequestsPage;
use crate::merge_request_poller;
use crate::workspace_view::close_merge_request_toast;

const SNOOZE: &str = "Snooze";
const STOP: &str = "Stop reminding";
const RESUME: &str = "Resume reminders";

/// The menu S opened at the selected row, until it is dismissed.
pub(super) struct SnoozeMenu {
    key: Key,
    menu: Entity<PopupMenu>,
    _dismissed: Subscription,
}

/// The right-click menu's reminder entries for merge request `key`, whose reminders stand at
/// `hold`: the Snooze submenu, then Stop reminding unless stopped, Resume reminders when held.
pub(super) fn row_items(
    menu: PopupMenu,
    key: Key,
    hold: ReminderHold,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    menu.separator()
        .submenu(SNOOZE, window, cx, move |menu, _, _| presets(menu, key))
        .when(hold != ReminderHold::Stopped, |menu| {
            menu.item(PopupMenuItem::new(STOP).on_click(move |_, window, cx| {
                stop(key, window, cx);
            }))
        })
        .when(hold.held(), |menu| menu.item(resume_item(key)))
}

/// The Snooze presets, each snoozing merge request `key`.
fn presets(menu: PopupMenu, key: Key) -> PopupMenu {
    SNOOZE_PRESETS.iter().fold(menu, |menu, &(label, hours)| {
        menu.item(PopupMenuItem::new(label).on_click(move |_, window, cx| {
            snooze(key, hours, window, cx);
        }))
    })
}

/// S's menu for merge request `key`: the presets, and Resume reminders when `hold` is held;
/// dismissed, it gives the keyboard back to `focus`.
fn snooze_menu(
    key: Key,
    hold: ReminderHold,
    focus: FocusHandle,
    window: &mut Window,
    cx: &mut App,
) -> Entity<PopupMenu> {
    PopupMenu::build(window, cx, move |menu, _, _| {
        presets(menu, key)
            .when(hold.held(), |menu| menu.separator().item(resume_item(key)))
            .action_context(focus.clone())
    })
}

fn resume_item(key: Key) -> PopupMenuItem {
    PopupMenuItem::new(RESUME)
        .on_click(move |_, _, cx| merge_request_poller::resume_reminders(key, cx))
}

fn snooze(key: Key, hours: u32, window: &mut Window, cx: &mut App) {
    merge_request_poller::snooze(key, hours, cx);
    close_merge_request_toast(key, window, cx);
}

fn stop(key: Key, window: &mut Window, cx: &mut App) {
    merge_request_poller::stop_reminders(key, cx);
    close_merge_request_toast(key, window, cx);
}

impl MergeRequestsPage {
    /// The selected merge request and where its reminders stand now, when it was reminded
    /// for its current state.
    fn selected_hold(&self, cx: &App) -> Option<(Key, ReminderHold)> {
        let key = self.selected?;
        let view = merge_request_poller::view(cx);
        view.sections.position(key)?;
        let hold = view.reminder_holds.get(&key)?;
        Some((key, hold.at(super::list::now())))
    }

    /// X: stop the selected merge request's reminders, or resume them once stopped.
    pub(super) fn toggle_stop(&self, window: &mut Window, cx: &mut App) {
        match self.selected_hold(cx) {
            Some((key, ReminderHold::Stopped)) => merge_request_poller::resume_reminders(key, cx),
            Some((key, _)) => stop(key, window, cx),
            None => {}
        }
    }

    /// S: the Snooze presets (and Resume reminders when held) as a menu at the selected row;
    /// it takes the keyboard and gives it back to the list when dismissed.
    pub(super) fn open_snooze_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((key, hold)) = self.selected_hold(cx) else {
            return;
        };
        let menu = snooze_menu(key, hold, self.focus.clone(), window, cx);
        let dismissed = cx.subscribe(&menu, |page, menu, _: &DismissEvent, cx| {
            if page
                .snooze_menu
                .as_ref()
                .is_some_and(|open| open.menu == menu)
            {
                page.snooze_menu = None;
                cx.notify();
            }
        });
        menu.focus_handle(cx).focus(window, cx);
        self.snooze_menu = Some(SnoozeMenu {
            key,
            menu,
            _dismissed: dismissed,
        });
        cx.notify();
    }

    /// S's menu whose row isn't drawn any more (it left the list, or the list went): dropped,
    /// the keyboard back on the page.
    pub(super) fn drop_unshown_snooze_menu(
        &mut self,
        listed: bool,
        sections: &Sections,
        window: &mut Window,
        cx: &mut App,
    ) {
        let Some(open) = &self.snooze_menu else {
            return;
        };
        if listed && sections.position(open.key).is_some() {
            return;
        }
        self.snooze_menu = None;
        let focus = self.focus.clone();
        window.defer(cx, move |window, cx| window.focus(&focus, cx));
    }

    /// S's menu, drawn under row `key` when it was opened there.
    pub(super) fn snooze_menu_at(&self, key: Key) -> Option<AnyElement> {
        let open = self.snooze_menu.as_ref().filter(|open| open.key == key)?;
        let menu = anchored()
            .snap_to_window_with_margin(px(8.))
            .child(open.menu.clone());
        let under_row = div()
            .debug_selector(|| "merge-requests-snooze-menu".into())
            .absolute()
            .left_4()
            .bottom_0()
            .child(deferred(menu).with_priority(POPUP_PRIORITY));
        Some(under_row.into_any_element())
    }
}
