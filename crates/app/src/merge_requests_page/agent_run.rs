//! Starting an agent on a merge request (docs/ux-decisions.md "Merge Requests page", the
//! Agent prompts entries): the prompt set for its review state in Settings → Merge Requests,
//! filled in (`workspace_model::gitlab::agent_prompt`), offered as "Run <prompt>" in the row's
//! menu and run on the selected row by A. The page asks the workspace to open the agent's tab
//! ([`MergeRequestsPageEvent::RunAgent`]); a prompt refused or an agent not found toasts.

use gpui_kit::component::WindowExt;
use gpui_kit::component::menu::PopupMenuItem;
use gpui_kit::component::notification::Notification;
use gpui_kit::{App, Context, WeakEntity, Window};
use term_core::SessionKind;
use workspace_model::AgentId;
use workspace_model::gitlab::agent_prompt::{self, AgentRun, Offer, PromptSlot, RunProblem};
use workspace_model::gitlab::merge_requests::MergeRequest;
use workspace_model::gitlab::review_state::Key;

use super::{MergeRequestsPage, MergeRequestsPageEvent};
use crate::launcher::Launchers;
use crate::{merge_request_poller, settings_file};

/// The run offered on merge request `key` as listed: none when it isn't, or when no prompt is
/// set for its state.
pub(super) fn offer(key: Key, cx: &App) -> Option<Offer> {
    let sections = merge_request_poller::view(cx).sections;
    let is_key = |request: &&MergeRequest| (request.project_id, request.iid) == key;
    let mine = sections.mine.iter().any(|request| is_key(&request));
    let request = sections.requests().find(is_key)?;
    let settings = settings_file::settings(cx);
    let template = settings.agent_prompt(PromptSlot::of(mine, request.review)?)?;
    let agent = settings.prompt_agent();
    let program = installed_program(agent, cx);
    let windows = cfg!(windows);
    Some(agent_prompt::offer(
        template,
        request,
        agent,
        program.as_deref(),
        windows,
    ))
}

/// Where `agent` was found on this machine at start; none when it wasn't (or in tests
/// without [`Launchers`]).
fn installed_program(agent: AgentId, cx: &App) -> Option<String> {
    let Launchers(launchers) = cx.try_global::<Launchers>()?;
    let launcher = launchers
        .iter()
        .find(|launcher| launcher.kind == SessionKind::Agent(agent))?;
    let program = launcher.program.as_deref()?;
    Some(program.to_string_lossy().into_owned())
}

/// The row menu's "Run <prompt>", disabled while the agent isn't found.
pub(super) fn run_item(offer: Offer, page: WeakEntity<MergeRequestsPage>) -> PopupMenuItem {
    let not_found = matches!(offer.run, Err(RunProblem::NotFound(_)));
    let run = offer.run;
    PopupMenuItem::new(offer.label)
        .disabled(not_found)
        .on_click(move |_, window, cx| {
            let run = run.clone();
            let _ = page.update(cx, |page, cx| page.start_run(run, window, cx));
        })
}

impl MergeRequestsPage {
    /// A: run the selected merge request's prompt; nothing without a selection or a prompt.
    pub(super) fn run_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(offer) = self.selected.and_then(|key| offer(key, cx)) else {
            return;
        };
        self.start_run(offer.run, window, cx);
    }

    /// Ask the workspace to open the agent's tab, or say why it can't: a warning for an agent
    /// not found, an error for a refused prompt.
    fn start_run(
        &mut self,
        run: Result<AgentRun, RunProblem>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let problem = match run {
            Ok(run) => return cx.emit(MergeRequestsPageEvent::RunAgent(run)),
            Err(problem) => problem,
        };
        let toast = match &problem {
            RunProblem::NotFound(_) => Notification::warning(problem.text()),
            RunProblem::Refused(_) => Notification::error(problem.text()),
        };
        window.push_notification(toast, cx);
    }
}
