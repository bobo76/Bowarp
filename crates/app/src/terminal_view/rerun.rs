//! "Restart running commands": the command a shell tab was still running when the window
//! closed is saved with the tabs, and the restored tab types it again once its shell shows
//! its first prompt.

use std::time::Duration;

use gpui_kit::Context;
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

impl TerminalView {
    /// The command this shell tab runs now, when it can be run again after a restart: a shell
    /// whose integration reports the command line, and a command history would record.
    pub fn restartable_command(&self) -> Option<&str> {
        if !self.supports_last_command() {
            return None;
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
        self.restart_task = Some(cx.spawn(async move |this, cx| {
            for _ in 0..PROMPT_POLLS {
                let Ok(ready) = this.read_with(cx, |view, _| view.at_empty_prompt()) else {
                    return;
                };
                if ready {
                    let _ = this.update(cx, |view, cx| view.type_text(format!("{command}\r"), cx));
                    return;
                }
                cx.background_executor().timer(PROMPT_POLL).await;
            }
            log::warn!("no shell prompt to restart a command at: dropped");
        }));
    }

    /// Whether a command restart waits for the shell's prompt.
    #[cfg(all(test, unix))]
    pub(crate) fn restart_pending(&self) -> bool {
        self.restart_task.is_some()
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
