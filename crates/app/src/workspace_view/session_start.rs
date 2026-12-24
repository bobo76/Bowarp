//! Starting tabs' programs off the UI thread: a new or restored tab shows at once and goes again
//! when its program can't start; an existing tab keeps its ended session until the next one runs.

use std::io;

use gpui_kit::component::WindowExt;
use gpui_kit::component::notification::Notification;
use gpui_kit::{App, AppContext, Context, Entity, WeakEntity, Window};
use term_core::LaunchSpec;

use super::{TabSubscriptions, WorkspaceView};
use crate::launcher;
use crate::settings_file;
use crate::shell_integration;
use crate::terminal_view::{ProgramStart, StartOutcome, StatusReporting, TerminalView};

/// Told how a start went. The session's events reach its view only after this.
pub(super) type StartDone =
    Box<dyn FnOnce(&mut WorkspaceView, io::Result<()>, &mut Window, &mut Context<WorkspaceView>)>;

/// A session to show, whose program still has to start.
pub(super) struct PreparedSession {
    pub(super) view: Entity<TerminalView>,
    pub(super) view_events: TabSubscriptions,
    pub(super) start: PendingStart,
}

pub(super) struct PendingStart {
    /// Weak: closing the tab ends the session, started or not.
    view: WeakEntity<TerminalView>,
    program: ProgramStart,
}

/// Say that `program` could not start.
pub(super) fn notify_start_failed(
    program: &str,
    err: &io::Error,
    window: &mut Window,
    cx: &mut App,
) {
    let message = format!("Failed to start {program}: {err}");
    log::error!("{message}");
    window.push_notification(Notification::error(message), cx);
}

impl WorkspaceView {
    /// A new session of `spec` for tab `tab_id`, listened to; [`Self::run_start`] starts it.
    pub(super) fn prepare_session(
        &mut self,
        tab_id: u64,
        spec: &LaunchSpec,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> PreparedSession {
        // Used up even when the start fails: the failed session's plugin folder is removed on
        // another thread, which must not find the next session's folder there.
        let session_id = self.next_session_id;
        self.next_session_id += 1;
        let mut launch = spec.clone();
        // First: a shell with integration also gets the agents' hooks.
        let typed_agents = settings_file::settings(cx).typed_agent_status.is_on();
        shell_integration::attach(&mut launch, typed_agents);
        let attachment = self.hooks.as_ref().map_or_else(Default::default, |hooks| {
            hooks.attach(session_id, &mut launch)
        });
        let reporting = if attachment.reports_full_activity() {
            StatusReporting::Hooks
        } else {
            StatusReporting::OutputActivity
        };
        let shell_key = launcher::shell_key(&self.launchers, spec);
        let plugins = attachment.plugins;
        let (view, program) =
            TerminalView::prepare(session_id, &launch, reporting, plugins, shell_key, cx);
        let view_events = self.listen_to_tab(tab_id, &view, window, cx);
        let start = PendingStart {
            view: view.downgrade(),
            program,
        };
        PreparedSession {
            view,
            view_events,
            start,
        }
    }

    /// Start a prepared session's program in the background, then tell `done` and the view.
    pub(super) fn run_start(
        &mut self,
        start: PendingStart,
        done: StartDone,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let PendingStart { view, program } = start;
        #[cfg(test)]
        if !cx.has_global::<crate::terminal_view::test_sessions::BackgroundStarts>() {
            self.finish_start(&view, program.run(), done, window, cx);
            return;
        }
        let running = cx.background_spawn(async move { program.run() });
        cx.spawn_in(window, async move |workspace, cx| {
            let outcome = running.await;
            let _ = workspace.update_in(cx, |workspace, window, cx| {
                workspace.finish_start(&view, outcome, done, window, cx);
            });
        })
        .detach();
    }

    fn finish_start(
        &mut self,
        view: &WeakEntity<TerminalView>,
        outcome: StartOutcome,
        done: StartDone,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        struct AgentHooksUnavailable;
        if let Some(warning) = outcome.hooks_warning {
            log::warn!("{warning}");
            window.push_notification(
                Notification::warning(warning)
                    .id::<AgentHooksUnavailable>()
                    .autohide(false),
                cx,
            );
        }
        let started = outcome.result.is_ok();
        done(self, outcome.result, window, cx);
        if started && let Some(view) = view.upgrade() {
            view.update(cx, |view, cx| view.program_started(cx));
        }
    }

    /// Take out tab `tab_id`, whose program could not start, selecting `selected_before` again
    /// if the user went nowhere else meanwhile.
    pub(super) fn drop_failed_tab(
        &mut self,
        tab_id: u64,
        selected_before: Option<u64>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let selected = self.active_tab().is_some_and(|tab| tab.id == tab_id);
        if selected
            && !self.shows_page()
            && let Some(before) = selected_before.and_then(|id| self.tab_index(id))
        {
            self.select_tab(before, window, cx);
            self.focus_after_close(window, cx);
        }
        // A file opened beside it meanwhile may have unsaved edits: the tab stays when the user
        // cancels the question.
        if let Some(index) = self.tab_index(tab_id) {
            let view = self.tabs[index].view.clone();
            view.update(cx, |view, cx| view.program_not_started(cx));
            self.close_tab_checking_edits(index, window, cx);
        }
    }

    /// Start `spec` as tab `index`'s next session, which takes the current one's place once it
    /// runs; `done` then gets the tab's index, or why the current one stays. Nothing while
    /// another one is starting.
    pub(super) fn replace_tab_session(
        &mut self,
        index: usize,
        spec: LaunchSpec,
        done: impl FnOnce(&mut Self, io::Result<usize>, &mut Window, &mut Context<Self>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.tabs[index].replacing {
            return;
        }
        self.tabs[index].replacing = true;
        let tab_id = self.tabs[index].id;
        let session = self.prepare_session(tab_id, &spec, window, cx);
        let (view, view_events) = (session.view, session.view_events);
        let done: StartDone = Box::new(move |workspace, result, window, cx| {
            let index = workspace.tab_index(tab_id);
            if let Some(index) = index {
                workspace.tabs[index].replacing = false;
            }
            let (Some(index), Ok(())) = (index, &result) else {
                if let Some(hooks) = &workspace.hooks {
                    hooks.remove_session(view.read(cx).id());
                }
                if let (Some(_), Err(err)) = (index, result) {
                    done(workspace, Err(err), window, cx);
                }
                return;
            };
            workspace.swap_tab_view(index, view, view_events, spec, window, cx);
            done(workspace, Ok(index), window, cx);
        });
        self.run_start(session.start, done, window, cx);
    }
}
