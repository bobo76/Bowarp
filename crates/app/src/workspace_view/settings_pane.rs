//! The settings page, shown in place of the selected tab (terminal and file viewer), and its
//! row in the sidebar.

use std::path::PathBuf;

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{IconName, Selectable, Sizable, WindowExt};
use gpui_kit::{AnyElement, App, Context, FocusHandle, IntoElement, Subscription, Window};

use super::WorkspaceView;
use crate::file_viewer::FilePlace;
use crate::gitlab_connection::GitLabTests;
use crate::gitlab_token::GitLabTokens;
use crate::project_folders::{self, ProjectFolders};
use crate::remote_hosts::HostChecks;
use crate::settings_file::{self, AppSettings};
use crate::settings_page::{KeyRecorder, SettingsStart};
use crate::sidebar;

pub(super) struct SettingsPane {
    /// Whether the sidebar shows the Settings row (at most one, not saved in `tabs.json`).
    open: bool,
    /// Whether the page shows in place of the selected tab's terminal (the Settings row is
    /// selected). The workspace's `active` keeps the tab shown again when the page goes.
    shown: bool,
    /// The keyboard goes here while the page shows, not to the hidden terminal.
    focus: FocusHandle,
    /// The page the settings open on, when they weren't drawn in the last frame.
    start: SettingsStart,
    _changes: [Subscription; 6],
}

impl SettingsPane {
    pub fn new(cx: &mut Context<WorkspaceView>) -> Self {
        // A change (from the page, or the file reloaded after a hand edit) redraws the page or
        // the terminal: both read the settings when drawn, and the terminal measures its cells
        // and resizes its pty then (a hidden tab does when it shows).
        let changes = cx.observe_global::<AppSettings>(|workspace, cx| {
            workspace.update_card_settings(cx);
            if workspace.settings.shown {
                // A subscription or its folder may have changed.
                workspace.refresh_changed_project_folders(cx);
            }
            cx.notify();
        });
        // A Keyboard page row starts or stops recording a keystroke.
        let recorder = cx.observe_global::<KeyRecorder>(|_, cx| cx.notify());
        // A Remote hosts check starts or ends; while the page is hidden it reads them when
        // shown again.
        let checks = cx.observe_global::<HostChecks>(|workspace, cx| {
            if workspace.settings.shown {
                cx.notify();
            }
        });
        // A GitLab token is read, saved or removed.
        let tokens = cx.observe_global::<GitLabTokens>(|workspace, cx| {
            if workspace.settings.shown {
                cx.notify();
            }
        });
        // A GitLab connection test starts or ends.
        let tests = cx.observe_global::<GitLabTests>(|workspace, cx| {
            if workspace.settings.shown {
                cx.notify();
            }
        });
        // A project folder check or suggestion ends.
        let folders = cx.observe_global::<ProjectFolders>(|workspace, cx| {
            if workspace.settings.shown {
                cx.notify();
            }
        });
        Self {
            open: false,
            shown: false,
            focus: cx.focus_handle(),
            start: SettingsStart::First,
            _changes: [changes, recorder, checks, tokens, tests, folders],
        }
    }

    /// Whether the page hides the selected tab's terminal and file viewer.
    pub fn shows_page(&self) -> bool {
        self.shown
    }

    /// Give the selected tab its place back; the Settings row stays.
    pub fn hide_page(&mut self) {
        self.shown = false;
    }

    pub fn focus(&self) -> &FocusHandle {
        &self.focus
    }

    pub fn start(&self) -> SettingsStart {
        self.start
    }
}

impl WorkspaceView {
    fn toggle_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.settings.shown && self.settings.focus.contains_focused(window, cx) {
            self.close_settings(window, cx);
        } else {
            self.open_settings(window, cx);
        }
    }

    /// Show the settings page in place of the selected tab (terminal and viewer), adding the
    /// sidebar's Settings row if it isn't there (the title bar button, or selecting the row).
    pub(super) fn open_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_settings_at(SettingsStart::First, window, cx);
    }

    /// [`Self::open_settings`], on `start`'s page unless the settings already show.
    pub(super) fn open_settings_at(
        &mut self,
        start: SettingsStart,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // The file may have been edited by hand since: the page shows what it holds now.
        settings_file::reload(cx);
        self.settings.open = true;
        if !self.settings.shown {
            self.hide_shown_content(cx);
            self.settings.shown = true;
            self.settings.start = start;
            self.refresh_project_folders(cx);
        }
        window.focus(&self.settings.focus, cx);
        cx.notify();
    }

    /// Check the Merge Requests subscriptions' folders and suggest ones from the local tabs'
    /// folders (`project_folders`).
    fn refresh_project_folders(&self, cx: &mut Context<Self>) {
        project_folders::refresh(|cx| self.local_folders_selected_first(cx), cx);
    }

    /// [`Self::refresh_project_folders`], when the subscriptions or their folders changed.
    fn refresh_changed_project_folders(&self, cx: &mut Context<Self>) {
        project_folders::refresh_if_changed(|cx| self.local_folders_selected_first(cx), cx);
    }

    /// The local tabs' folders, the selected tab's first, then in sidebar order.
    fn local_folders_selected_first(&self, cx: &App) -> Vec<PathBuf> {
        let selected = self.active_tab().map(|tab| tab.id);
        let order = selected.into_iter().chain(self.layout.tabs());
        order
            .filter_map(|id| self.tabs.iter().find(|tab| tab.id == id))
            .filter(|tab| tab.spec.host.is_none())
            .filter_map(|tab| tab.view.read(cx).current_folder())
            .collect()
    }

    /// Remove the Settings row; if its page showed, the tab selected before shows again (the
    /// empty state while no tab is open).
    pub(super) fn close_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.settings.open = false;
        if self.settings.shown {
            if self.tabs.is_empty() {
                self.settings.hide_page();
                self.focus_active(window, cx);
            } else {
                self.activate(self.active, window, cx);
            }
        }
        cx.notify();
    }

    /// "Open settings file": settings.json (created with the current settings if missing) in
    /// the selected tab's file viewer; the page gives the tab its place back (the row stays).
    /// With no tab there is no viewer to show it in: the page's button is disabled then.
    pub(super) fn open_settings_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(path) = settings_file::file_to_open(cx) else {
            // A failed write shows in the page's banner.
            if settings_file::file(cx).path().is_none() {
                let message = "There is no config folder (no home folder) to keep settings in";
                window.push_notification(Notification::error(message), cx);
            }
            return;
        };
        // With the panes off the file goes to the system's handler, as a button press asks.
        if !settings_file::file_panes(cx).panes_enabled() {
            cx.open_with_system(&path);
            return;
        }
        if let Some(id) = self.active_tab().map(|tab| tab.id) {
            self.open_file_in(id, path, FilePlace::default(), window, cx);
        }
    }

    pub(super) fn settings_button(&self, cx: &mut Context<Self>) -> impl IntoElement {
        Button::new("open-settings")
            .icon(IconName::Settings)
            .ghost()
            .small()
            .selected(self.settings.shown)
            .tooltip("Settings")
            .on_click(cx.listener(|workspace, _, window, cx| workspace.toggle_settings(window, cx)))
    }

    /// The sidebar's Settings row, while it is open. `list_focused`: the tab list has the
    /// keyboard, so the row shows the focus ring while the page shows.
    pub(super) fn render_settings_row(
        &self,
        list_focused: bool,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !self.settings.open {
            return None;
        }
        let row = sidebar::settings_row(
            self.settings.shown,
            list_focused && self.settings.shows_page(),
            cx.listener(|workspace, _, window, cx| workspace.open_settings(window, cx)),
            cx.listener(|workspace, _, window, cx| {
                cx.stop_propagation();
                workspace.close_settings(window, cx);
            }),
            cx,
        );
        Some(row.into_any_element())
    }
}

#[cfg(test)]
mod tests;
