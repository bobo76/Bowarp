//! Reopening the last run's tabs: all show at once, and their programs start one after the
//! other in the background, the selected tab's first.

use gpui_kit::component::WindowExt;
use gpui_kit::component::notification::Notification;
use gpui_kit::{Context, Window};
use workspace_model::{Layout, TabsState};

use super::WorkspaceView;
use super::session_start::PendingStart;
use crate::launcher::{self, launch_name};
use crate::settings_file;
use crate::tabs_file;

/// The restored tabs whose programs still have to start.
#[derive(Default)]
pub(super) struct Restoring {
    waiting: Vec<WaitingTab>,
    /// One, or more when the user selects tabs that still wait.
    starting: usize,
    any_started: bool,
    failures: Vec<String>,
}

#[cfg(test)]
impl Restoring {
    pub(super) fn waiting_ids(&self) -> Vec<u64> {
        self.waiting.iter().map(|tab| tab.id).collect()
    }
}

struct WaitingTab {
    id: u64,
    program: String,
    start: PendingStart,
}

impl WorkspaceView {
    /// Reopen the tabs saved when the window last closed, each in its last folder, with the
    /// same layout and selection. A tab that fails to start goes again and is reported; when
    /// all do, the default shell opens. The groups come back even when no tab does. Returns
    /// whether there was a tab to reopen.
    pub fn restore(
        &mut self,
        state: TabsState,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let mut restoring = Restoring::default();
        let restarts = settings_file::workspace_features(cx).restarts_running_commands();
        let (layout, selected) = state.layout.filter_map_selected(state.selected, |saved| {
            let spec = tabs_file::launch_spec(&saved);
            let id = self.next_session_id;
            let session = self.prepare_session(id, &spec, window, cx);
            session.view.update(cx, |view, cx| {
                view.restore_last_command(saved.last_command, cx);
                if restarts && let Some(command) = saved.running_command {
                    view.restart_command(command, cx);
                }
                if let Some(conversation) = saved.conversation {
                    view.offer_resume(conversation, cx);
                }
            });
            restoring.waiting.push(WaitingTab {
                id,
                program: launch_name(&spec).to_owned(),
                start: session.start,
            });
            self.push_tab(id, session.view, session.view_events, spec, saved.meta);
            Some(id)
        });
        self.layout = Layout::restore(layout);
        self.sync_order(cx);
        if self.tabs.is_empty() {
            return false;
        }
        let selected = selected.or_else(|| self.tabs.first().map(|tab| tab.id));
        for tab in self.tabs.iter().filter(|tab| Some(tab.id) != selected) {
            tab.view.update(cx, |view, _| view.hide());
        }
        self.restoring = Some(restoring);
        // Selecting it starts it; the others follow.
        if let Some(index) = selected.and_then(|id| self.tab_index(id)) {
            self.activate(index, window, cx);
        }
        self.start_next_restored(window, cx);
        true
    }

    /// Start restored tab `tab_id` now, if it still waits for its turn.
    pub(super) fn start_restored(
        &mut self,
        tab_id: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(restoring) = &mut self.restoring else {
            return;
        };
        let Some(position) = restoring.waiting.iter().position(|tab| tab.id == tab_id) else {
            return;
        };
        let WaitingTab { program, start, .. } = restoring.waiting.remove(position);
        restoring.starting += 1;
        let done = Box::new(
            move |workspace: &mut Self, result, window: &mut Window, cx: &mut Context<Self>| {
                workspace.on_restored_start(tab_id, &program, result, window, cx);
            },
        );
        self.run_start(start, done, window, cx);
    }

    fn on_restored_start(
        &mut self,
        tab_id: u64,
        program: &str,
        result: std::io::Result<()>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let closed = self.tab_index(tab_id).is_none();
        let failure = result.err().filter(|_| !closed);
        if let Some(restoring) = &mut self.restoring {
            restoring.starting -= 1;
            restoring.any_started |= failure.is_none();
            restoring
                .failures
                .extend(failure.as_ref().map(|err| format!("{program}: {err}")));
        }
        if failure.is_some() {
            self.drop_failed_tab(tab_id, None, window, cx);
        }
        self.start_next_restored(window, cx);
    }

    fn start_next_restored(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let next = match &self.restoring {
            Some(restoring) if restoring.starting == 0 => restoring.waiting.first(),
            _ => return,
        };
        if let Some(id) = next.map(|tab| tab.id) {
            self.start_restored(id, window, cx);
            return;
        }
        let Some(restored) = self.restoring.take() else {
            return;
        };
        if !restored.failures.is_empty() {
            let message = format!("Could not reopen {}", restored.failures.join("; "));
            log::error!("{message}");
            window.push_notification(Notification::error(message), cx);
        }
        if !restored.any_started && self.tabs.is_empty() {
            let folder = std::env::current_dir().ok();
            let settings = settings_file::settings(cx);
            let shell = launcher::startup_shell(&self.launchers, settings, folder);
            self.open_first_tab(shell, window, cx);
        }
    }
}
