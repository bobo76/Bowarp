//! Start-up problems the window shows instead of exiting: a first tab that would not start
//! and bad command-line arguments leave the window without a tab, and the empty state then
//! says why (`StartFailure`); with restored tabs, a toast says it instead.

use gpui_kit::component::WindowExt;
use gpui_kit::component::notification::Notification;
use gpui_kit::{Context, Window};
use term_core::{LaunchSpec, SessionKind};
use workspace_model::StartError;

use super::WorkspaceView;
use super::session_start::StartDone;
use crate::launcher::launch_name;

/// Why the window has no tab after start-up, shown above the empty state's launchers until a
/// tab opens.
pub(super) struct StartFailure {
    pub(super) error: StartError,
    /// What Retry starts again; `None` when retrying cannot help (bad arguments).
    retry: Option<LaunchSpec>,
}

impl WorkspaceView {
    /// Open the first tab; when it would not start, the empty state says why and offers Retry,
    /// and the launchers open in its folder.
    pub fn open_first_tab(
        &mut self,
        spec: LaunchSpec,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let retry = spec.clone();
        let failed =
            move |workspace: &mut Self, error, window: &mut Window, cx: &mut Context<Self>| {
                workspace.report_start_failure(error, retry, window, cx);
            };
        self.start_with_fallback(spec, failed, window, cx);
    }

    /// Say why `retry` didn't start: in a toast when the window has a tab, else in the empty
    /// state, whose launchers then open in its folder.
    fn report_start_failure(
        &mut self,
        error: StartError,
        retry: LaunchSpec,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.tabs.is_empty() {
            self.warn_start_error(&error, window, cx);
            return;
        }
        self.last_closed_folder = retry.cwd.clone();
        self.show_start_failure(error, Some(retry), window, cx);
    }

    /// Show `error` in the empty state (the window has no tab) and give it the keyboard.
    pub fn show_start_failure(
        &mut self,
        error: StartError,
        retry: Option<LaunchSpec>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.start_failure = Some(StartFailure { error, retry });
        self.focus_empty_state(window, cx);
    }

    /// Start `spec` in a new tab; an installed but broken shell falls back to the platform's
    /// automatic shell, with a warning. `failed` learns why no tab opened. Each failure is
    /// also printed to stderr.
    fn start_with_fallback(
        &mut self,
        spec: LaunchSpec,
        failed: impl FnOnce(&mut Self, StartError, &mut Window, &mut Context<Self>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let fallback = (spec.kind == SessionKind::Shell && spec.program.is_some())
            .then(|| LaunchSpec::shell(spec.cwd.clone()));
        let program = launch_name(&spec).to_owned();
        let done: StartDone = Box::new(move |workspace, result, window, cx| {
            let Err(err) = result else {
                return;
            };
            eprintln!("agent-workspace: failed to start {program}: {err}");
            let Some(fallback) = fallback else {
                failed(
                    workspace,
                    StartError::launch(program, err.to_string()),
                    window,
                    cx,
                );
                return;
            };
            let fallback_name = launch_name(&fallback).to_owned();
            let done: StartDone = Box::new(move |workspace, result, window, cx| {
                let Err(fallback_err) = result else {
                    let message = format!("Could not start {program}: {err}");
                    workspace.warn_shell_fallback(message, window, cx);
                    return;
                };
                eprintln!("agent-workspace: failed to start {fallback_name}: {fallback_err}");
                let both = format!("{err}. The fallback shell failed too: {fallback_err}");
                failed(workspace, StartError::launch(program, both), window, cx);
            });
            workspace.open_first(fallback, done, window, cx);
        });
        self.open_first(spec, done, window, cx);
    }

    fn open_first(
        &mut self,
        spec: LaunchSpec,
        done: StartDone,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_tab_once(spec, Vec::new(), self.below_selected(), done, window, cx);
    }

    /// Start the failed launch again; a new failure replaces the error shown and counts.
    pub(super) fn retry_start(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(spec) = self
            .start_failure
            .as_ref()
            .and_then(|failure| failure.retry.clone())
        else {
            return;
        };
        let retry = spec.clone();
        let failed =
            move |workspace: &mut Self, latest, window: &mut Window, cx: &mut Context<Self>| {
                let Some(failure) = &mut workspace.start_failure else {
                    // Another tab opened meanwhile, which cleared the error shown.
                    workspace.report_start_failure(latest, retry, window, cx);
                    return;
                };
                failure.error.retry_failed(latest);
                cx.notify();
            };
        self.start_with_fallback(spec, failed, window, cx);
    }

    /// Say `error` in a toast until dismissed: tabs were restored, so the window has a tab.
    pub fn warn_start_error(
        &self,
        error: &StartError,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let notification = Notification::error(error.details().join("\n"))
            .title(error.heading())
            .autohide(false);
        // Startup runs before the notification layer's root exists.
        cx.defer_in(window, move |_, window, cx| {
            window.push_notification(notification, cx);
        });
    }

    /// A warning shown from start-up until dismissed.
    pub fn warn_until_dismissed(
        &self,
        message: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Startup runs before the notification layer's root exists.
        cx.defer_in(window, move |_, window, cx| {
            window.push_notification(Notification::warning(message).autohide(false), cx);
        });
    }
}
