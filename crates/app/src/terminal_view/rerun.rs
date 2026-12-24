//! "Restart running commands": the command a shell tab was still running when the window
//! closed is saved with the tabs, and the restored tab types it again once its shell shows
//! its first prompt.

use std::time::Duration;

use gpui_kit::{Context, Task};
use workspace_model::is_recordable;

use super::TerminalView;
use crate::settings_file;

/// How often a restored tab checks whether its shell shows its prompt yet.
const PROMPT_POLL: Duration = Duration::from_millis(100);
/// How many checks before a restored tab gives up its command (30 s): a shell whose rc files
/// wait for input, or whose integration never reports a prompt.
const PROMPT_POLLS: u32 = 300;

/// The command this tab would run again after a restart started or ended: the tabs are saved,
/// so a crash doesn't rerun a command that had finished.
pub struct RunningCommandChanged;

/// A restored tab's command waiting for the shell's first prompt.
pub(super) struct PendingRestart {
    command: String,
    _task: Task<()>,
}

impl TerminalView {
    /// The command this shell tab runs now, or waits to run again, when it can be run again
    /// after a restart: a shell whose integration reports the command line, and a command
    /// history would record. A restored command still waiting for its prompt counts, so a save
    /// before the prompt keeps it.
    pub fn restartable_command(&self) -> Option<&str> {
        if !self.supports_last_command() {
            return None;
        }
        if let Some(pending) = &self.pending_restart {
            return Some(&pending.command);
        }
        self.running_command
            .as_ref()?
            .command
            .as_deref()
            .filter(|command| is_recordable(command))
    }

    /// A restored tab was running `command` when the window closed: run it once the shell
    /// waits at an empty prompt. Typing first, a command starting or the shell exiting drops
    /// it, and so does a prompt that doesn't come within [`PROMPT_POLLS`] checks.
    pub fn restart_command(&mut self, command: String, cx: &mut Context<Self>) {
        if !self.supports_last_command() || !is_recordable(&command) {
            return;
        }
        let line = format!("{command}\r");
        let task = cx.spawn(async move |this, cx| {
            let mut checks = 0;
            while checks < PROMPT_POLLS {
                let Ok((starting, ready)) =
                    this.read_with(cx, |view, _| (view.is_starting(), view.at_empty_prompt()))
                else {
                    return;
                };
                // The shell may wait for the other restored tabs before it starts.
                checks += u32::from(!starting);
                if ready {
                    let _ = this.update(cx, |view, cx| {
                        // Taken first, so typing it doesn't count as the user cancelling it.
                        view.pending_restart = None;
                        view.type_text(line, cx);
                    });
                    return;
                }
                cx.background_executor().timer(PROMPT_POLL).await;
            }
            log::warn!("no shell prompt to restart a command at: dropped");
            let _ = this.update(cx, |view, cx| view.cancel_restart(cx));
        });
        self.pending_restart = Some(PendingRestart {
            command,
            _task: task,
        });
    }

    /// Drop the restored command still waiting for its prompt, and save the tabs without it.
    pub(super) fn cancel_restart(&mut self, cx: &mut Context<Self>) {
        if self.pending_restart.take().is_some() {
            self.report_running_change(true, cx);
        }
    }

    /// Whether a command restart waits for the shell's prompt.
    #[cfg(all(test, unix))]
    pub(crate) fn restart_pending(&self) -> bool {
        self.pending_restart.is_some()
    }

    fn at_empty_prompt(&self) -> bool {
        self.session
            .prompt_input()
            .is_some_and(|input| input.text.is_empty())
    }

    /// Tell the workspace to save the tabs when the restartable command started or ended
    /// (`had`: there was one before the change), while "Restart running commands" is on.
    pub(super) fn report_running_change(&self, had: bool, cx: &mut Context<Self>) {
        let has = self.restartable_command().is_some();
        if (had || has) && settings_file::workspace_features(cx).restarts_running_commands() {
            cx.emit(RunningCommandChanged);
        }
    }
}
