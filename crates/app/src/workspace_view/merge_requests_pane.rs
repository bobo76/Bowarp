//! The Merge Requests page's place in the workspace: shown in place of the selected tab like
//! the Git and settings pages (the three take turns), with its row in the sidebar while open,
//! the toasts of the merge request alerts and reminders, and the count of merge requests with
//! something new or a reminder not seen on the row and the title-bar button
//! (docs/ux-decisions.md "Merge Requests page").

use std::collections::HashMap;
use std::fmt::Display;
use std::path::PathBuf;
use std::sync::Weak;

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::notification::{Notification, NotificationDelivery};
use gpui_kit::component::{Icon, Selectable, Sizable, WindowExt};
use gpui_kit::{
    AnyElement, App, AppContext, Context, ElementId, Entity, FocusHandle, IntoElement,
    ParentElement, SharedString, Subscription, Window, prelude::FluentBuilder,
};
use term_core::{LaunchSpec, SessionKind};
use workspace_model::gitlab::agent_prompt::{AgentRun, RunProblem};
use workspace_model::gitlab::review_state::Key;
use workspace_model::gitlab::seen::{self, Alert};
use workspace_model::{AgentId, ToastKind};

use super::{ToggleMergeRequestsPage, WorkspaceView};
use crate::assets::PULL_REQUEST_ICON;
use crate::launcher;
use crate::merge_request_poller::{self, MergeRequestPoller};
use crate::merge_requests_page::{MergeRequestsPage, MergeRequestsPageEvent};
use crate::settings_file::{self, AppSettings};
use crate::settings_page::SettingsStart;
use crate::{shortcuts, sidebar};

const TITLE: &str = "Merge Requests";
/// The title-bar button's element id.
const BUTTON_ID: &str = "open-merge-requests";
/// The summary toast's key.
const SUMMARY_ID: &str = "merge-request-alerts";

#[derive(Default)]
pub(super) struct MergeRequestsPane {
    /// The "Merge Requests page" switch as last applied: off, nothing opens the page.
    enabled: bool,
    /// Whether the sidebar shows the Merge Requests row (at most one, not saved in `tabs.json`).
    open: bool,
    /// Whether the page shows in place of the selected tab.
    shown: bool,
    /// Made the first time the page opens, then kept.
    page: Option<Entity<MergeRequestsPage>>,
    /// Follows the page's requests ([`MergeRequestsPageEvent`]).
    _page_events: Option<Subscription>,
    /// Follows the "Merge Requests page" switch (`apply_merge_requests_page_setting`).
    _switch: Option<Subscription>,
    /// [`merge_request_poller::alerts`]'s poll count last toasted (or held back).
    alerts_seen: u64,
    /// Follows the poller for new alerts and the count (`follow_merge_request_poller`).
    _alerts: Option<Subscription>,
    /// [`merge_request_poller::new_count`] as last drawn.
    new_count: usize,
    /// [`merge_request_poller::counts_a_reminder`] as last drawn (the tooltip's words).
    counts_reminder: bool,
    /// The working trees (their top folders) a run checks its branch out in, or asks about it:
    /// each held by its [`checkout`], so it is free however that ends.
    checkouts: HashMap<PathBuf, Weak<()>>,
    /// The alert toasts raised while the window was inactive.
    background_toasts: BackgroundToasts,
    /// Follows the window becoming active or inactive (`follow_window_activation`).
    _activation: Option<Subscription>,
}

/// Keys the alert toasts: one per merge request, one summary.
struct MergeRequestAlert;

impl MergeRequestsPane {
    pub fn new(window: &mut Window, cx: &mut Context<WorkspaceView>) -> Self {
        let switch = cx.observe_global_in::<AppSettings>(
            window,
            WorkspaceView::apply_merge_requests_page_setting,
        );
        let alerts = cx.observe_global_in::<MergeRequestPoller>(
            window,
            WorkspaceView::follow_merge_request_poller,
        );
        let activation =
            cx.observe_window_activation(window, WorkspaceView::follow_window_activation);
        Self {
            enabled: settings_file::merge_requests_page(cx),
            _switch: Some(switch),
            alerts_seen: merge_request_poller::alerts(cx).0,
            _alerts: Some(alerts),
            new_count: merge_request_poller::new_count(cx),
            counts_reminder: merge_request_poller::counts_a_reminder(cx),
            _activation: Some(activation),
            ..Self::default()
        }
    }

    /// Whether the "Merge Requests page" switch is on (the title-bar button shows).
    pub fn enabled(&self) -> bool {
        self.enabled
    }

    pub fn shows_page(&self) -> bool {
        self.shown
    }

    /// Give the selected tab its place back; the row stays.
    pub fn hide_page(&mut self, cx: &mut App) {
        if !self.shown {
            return;
        }
        self.shown = false;
        if let Some(page) = &self.page {
            page.update(cx, |page, _| page.hide());
        }
    }

    /// Where the keyboard goes while the page shows.
    pub fn focus(&self, cx: &App) -> Option<FocusHandle> {
        let page = self.page.as_ref().filter(|_| self.shown)?;
        Some(page.read(cx).focus_handle().clone())
    }

    /// The page, while it shows.
    pub fn shown_page(&self) -> Option<Entity<MergeRequestsPage>> {
        self.page.clone().filter(|_| self.shown)
    }
}

impl WorkspaceView {
    /// The title-bar button: back to the tab while the page has the keyboard, else open it.
    fn toggle_merge_requests(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let focused = self
            .merge_requests
            .focus(cx)
            .is_some_and(|focus| focus.contains_focused(window, cx));
        if focused {
            self.close_merge_requests(window, cx);
        } else {
            self.open_merge_requests(window, cx);
        }
    }

    /// The key: back to the tab while the page shows, else open it.
    pub(super) fn toggle_merge_requests_page(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.merge_requests.shown {
            self.close_merge_requests(window, cx);
        } else {
            self.open_merge_requests(window, cx);
        }
    }

    /// Show the page in place of the selected tab (or the page shown), adding the sidebar's
    /// row if it isn't there. Nothing while the switch is off.
    pub(super) fn open_merge_requests(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.merge_requests.enabled {
            return;
        }
        let page = self.merge_requests_page_entity(window, cx);
        self.merge_requests.open = true;
        if !self.merge_requests.shown {
            self.hide_shown_content(cx);
            self.merge_requests.shown = true;
        }
        page.update(cx, |page, cx| page.show(cx));
        let focus = page.read(cx).focus_handle().clone();
        window.focus(&focus, cx);
        cx.notify();
    }

    /// The page, made the first time it opens and kept after.
    fn merge_requests_page_entity(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<MergeRequestsPage> {
        if let Some(page) = &self.merge_requests.page {
            return page.clone();
        }
        let page = cx.new(MergeRequestsPage::new);
        let events = cx.subscribe_in(
            &page,
            window,
            |workspace, _, event, window, cx| match event {
                MergeRequestsPageEvent::OpenSettings => {
                    workspace.open_settings_at(SettingsStart::MergeRequests, window, cx);
                }
                MergeRequestsPageEvent::RunAgent(run) => workspace.run_agent(run, window, cx),
            },
        );
        self.merge_requests._page_events = Some(events);
        self.merge_requests.page = Some(page.clone());
        page
    }

    /// Settings changed: follow the "Merge Requests page" switch. Off closes the page and its
    /// row like Ctrl+Shift+W on the row; the page entity stays, hidden.
    pub(super) fn apply_merge_requests_page_setting(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let wanted = settings_file::merge_requests_page(cx);
        if wanted == self.merge_requests.enabled {
            return;
        }
        self.merge_requests.enabled = wanted;
        if !wanted {
            self.close_merge_requests(window, cx);
        }
        cx.notify();
    }

    /// Remove the row; if its page showed, the tab selected before shows again (the empty
    /// state while no tab is open).
    pub(super) fn close_merge_requests(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.merge_requests.open = false;
        if self.merge_requests.shown {
            if self.tabs.is_empty() {
                self.merge_requests.hide_page(cx);
                self.focus_active(window, cx);
            } else {
                self.activate(self.active, window, cx);
            }
        }
        cx.notify();
    }

    /// The poller changed: toast its new alerts, redraw a changed count.
    fn follow_merge_request_poller(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.show_merge_request_alerts(window, cx);
        let count = merge_request_poller::new_count(cx);
        let counts_reminder = merge_request_poller::counts_a_reminder(cx);
        if (count, counts_reminder)
            != (
                self.merge_requests.new_count,
                self.merge_requests.counts_reminder,
            )
        {
            self.merge_requests.new_count = count;
            self.merge_requests.counts_reminder = counts_reminder;
            cx.notify();
        }
    }

    /// Toast the poller's new alerts and reminders, one per merge request or one summary for
    /// more than [`seen::MAX_TOASTS`]; none while the page shows in the active window or in-app
    /// notifications are off (held back for good).
    fn show_merge_request_alerts(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (polls, alerts) = merge_request_poller::alerts(cx);
        if polls == self.merge_requests.alerts_seen {
            return;
        }
        self.merge_requests.alerts_seen = polls;
        let shows = settings_file::notifications(cx).shows(ToastKind::MergeRequestAlert);
        let page_in_view = self.merge_requests.shown && window.is_window_active();
        if page_in_view || !shows {
            return;
        }
        self.toast_merge_request_alerts(&alerts, window, cx);
    }

    /// One toast per merge request, or one summary for more than [`seen::MAX_TOASTS`].
    fn toast_merge_request_alerts(
        &mut self,
        alerts: &[Alert],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if alerts.len() > seen::MAX_TOASTS {
            let summary = Notification::info(seen::summary_text(alerts));
            self.push_merge_request_toast(summary, None, window, cx);
            return;
        }
        for alert in alerts.iter() {
            let toast = Notification::info(alert.text()).title(alert.title.clone());
            self.push_merge_request_toast(toast, Some(alert.key), window, cx);
        }
    }

    /// Push merge request `key`'s alert toast, or the summary without one. Its click shows the
    /// page, with `key` selected.
    fn push_merge_request_toast(
        &mut self,
        toast: Notification,
        key: Option<Key>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let workspace = cx.entity().downgrade();
        let id = key.map_or(SUMMARY_ID.into(), alert_id);
        let toast = toast
            .id1::<MergeRequestAlert>(id.clone())
            .delivery(NotificationDelivery::InApp)
            .on_click(move |_, window, cx| {
                let _ = workspace.update(cx, |workspace, cx| {
                    workspace.show_merge_request(key, window, cx);
                });
            });
        let toast = self.keep_toast_while_inactive(toast, id, window, cx);
        window.push_notification(toast, cx);
    }

    /// Show the page, with merge request `key` selected while it is listed.
    fn show_merge_request(
        &mut self,
        key: Option<Key>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_merge_requests(window, cx);
        let (Some(key), Some(page)) = (key, self.merge_requests.shown_page()) else {
            return;
        };
        page.update(cx, |page, cx| page.reveal(key, cx));
    }

    /// The title-bar button, with the count of merge requests with something new after the
    /// icon.
    pub(super) fn merge_requests_button(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let count = self.merge_requests.new_count;
        Button::new(BUTTON_ID)
            .icon(Icon::empty().path(PULL_REQUEST_ICON))
            .ghost()
            .small()
            .selected(self.merge_requests.shown)
            .tooltip(self.merge_requests_tooltip(cx))
            .when(count > 0, |button| {
                button.child(sidebar::new_count_chip(BUTTON_ID, count, cx))
            })
            .on_click(cx.listener(|workspace, _, window, cx| {
                workspace.toggle_merge_requests(window, cx);
            }))
    }

    /// The button's name and key, then the count in words.
    fn merge_requests_tooltip(&self, cx: &App) -> SharedString {
        let name = shortcuts::with_shortcut(TITLE, &ToggleMergeRequestsPage, cx);
        let words = match (
            self.merge_requests.new_count,
            self.merge_requests.counts_reminder,
        ) {
            (0, _) => return name,
            (count, true) => seen::new_or_reminder_count_text(count),
            (count, false) => seen::new_count_text(count),
        };
        format!("{name} · {words}").into()
    }

    /// The sidebar's Merge Requests row, while it is open. `list_focused`: the tab list has
    /// the keyboard, so the row shows the focus ring while the page shows.
    pub(super) fn render_merge_requests_row(
        &self,
        list_focused: bool,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !self.merge_requests.open {
            return None;
        }
        let row = sidebar::page_row(
            sidebar::PageRow {
                id: "merge-requests-row",
                heading: TITLE,
                label: TITLE.into(),
                icon: Icon::empty().path(PULL_REQUEST_ICON),
                selected: self.merge_requests.shown,
                focused: list_focused && self.merge_requests.shown,
                count: self.merge_requests.new_count,
            },
            cx.listener(|workspace, _, window, cx| workspace.open_merge_requests(window, cx)),
            cx.listener(|workspace, _, window, cx| {
                cx.stop_propagation();
                workspace.close_merge_requests(window, cx);
            }),
            cx,
        );
        Some(row.into_any_element())
    }
}

impl WorkspaceView {
    /// Open a new tab running `run`'s agent on its prompt like a `+` menu agent (below the
    /// selected tab, in its folder, on its host when remote) and select it, the page hiding
    /// behind its row. The prompt is the first start's argument only (`open_tab_once`). A
    /// folder set for the merge request's project changes the folder and place (`folder_run`),
    /// and its branch may be checked out there first (`checkout`).
    pub(super) fn run_agent(
        &mut self,
        run: &AgentRun,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(folder) = project_folder(run.project_id, cx) {
            let branch = match settings_file::settings(cx).gitlab_checkout_branch {
                true => Branch::CheckOutFirst,
                false => Branch::AsIs,
            };
            return self.run_agent_in(run, folder, branch, window, cx);
        }
        let spec = match self.agent_spec(run.agent, cx) {
            Ok(spec) => spec,
            Err(toast) => return window.push_notification(*toast, cx),
        };
        let first_start_args = run.agent.prompt_args(&run.prompt);
        let place = self.below_selected();
        self.open_tab_once_or_notify(spec, first_start_args, place, window, cx);
    }

    /// `agent`'s launch as the `+` menu makes it, or the toast saying why there is none.
    fn agent_spec(&self, agent: AgentId, cx: &App) -> Result<LaunchSpec, Box<Notification>> {
        let Some((host, folder)) = self.remote_origin(cx) else {
            return self.local_agent_spec(agent, cx);
        };
        let kind = SessionKind::Agent(agent);
        launcher::remote_spec(kind, &host, folder.as_deref(), settings_file::settings(cx))
            .map_err(|error| arguments_toast(agent, error))
    }

    /// `agent`'s launch on this machine in the new tab folder, or the toast saying why there
    /// is none.
    fn local_agent_spec(&self, agent: AgentId, cx: &App) -> Result<LaunchSpec, Box<Notification>> {
        self.local_agent_spec_in(agent, self.new_tab_folder(cx), cx)
    }

    /// `agent`'s launch on this machine in `folder`, or the toast saying why there is none.
    fn local_agent_spec_in(
        &self,
        agent: AgentId,
        folder: Option<PathBuf>,
        cx: &App,
    ) -> Result<LaunchSpec, Box<Notification>> {
        let settings = settings_file::settings(cx);
        let kind = SessionKind::Agent(agent);
        let launcher = self.launchers.iter().find(|launcher| launcher.kind == kind);
        match launcher.map(|launcher| launcher.configured_spec(folder, settings)) {
            Some(Ok(Some(spec))) => Ok(spec),
            Some(Err(error)) => Err(arguments_toast(agent, error)),
            _ => Err(Box::new(Notification::warning(
                RunProblem::NotFound(agent).text(),
            ))),
        }
    }
}

/// The toast for `agent`'s configured arguments that can't be used.
fn arguments_toast(agent: AgentId, error: impl Display) -> Box<Notification> {
    Box::new(Notification::error(format!(
        "{} arguments: {error}",
        agent.label()
    )))
}

/// One toast per merge request: a newer alert replaces the older.
fn alert_id((project_id, iid): Key) -> ElementId {
    ElementId::Name(format!("merge-request-alert-{project_id}-{iid}").into())
}

/// Close merge request `key`'s toast, if one shows (its reminders snoozed or stopped).
pub(crate) fn close_merge_request_toast(key: Key, window: &mut Window, cx: &mut App) {
    window.remove_notification1::<MergeRequestAlert>(alert_id(key), cx);
}

mod background_toasts;
mod checkout;
mod folder_run;
use self::background_toasts::BackgroundToasts;
use self::folder_run::{Branch, project_folder};
#[cfg(test)]
mod tests;
