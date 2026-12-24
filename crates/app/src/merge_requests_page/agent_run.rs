//! Starting an agent on a merge request (docs/ux-decisions.md "Merge Requests page", the Agent
//! prompts entries): the prompts set in Settings → Merge Requests for where it stands, filled in
//! (`workspace_model::gitlab::agent_prompt`), each offered as "Run <prompt>" in the row's menu, the
//! first run on the selected row by A and offered by "Run" on an alert's toast (the workspace's
//! `toast_run`). The page asks the workspace to open the agent's tab
//! ([`MergeRequestsPageEvent::RunAgent`]); a prompt refused or an agent not found toasts.

use gpui_kit::component::WindowExt;
use gpui_kit::component::menu::PopupMenuItem;
use gpui_kit::component::notification::Notification;
use gpui_kit::{App, Context, WeakEntity, Window};
use term_core::SessionKind;
use workspace_model::AgentId;
use workspace_model::gitlab::agent_prompt::{self, AgentRun, Offer, RunProblem};
use workspace_model::gitlab::merge_requests::MergeRequest;
use workspace_model::gitlab::review_state::Key;

use super::{MergeRequestsPage, MergeRequestsPageEvent};
use crate::launcher::Launchers;
use crate::{merge_request_poller, settings_file};

/// The runs offered on merge request `key` as listed, in the settings' order, the first being
/// A's: none when it isn't listed, or when no prompt is set for where it stands.
pub(super) fn offers(key: Key, cx: &App) -> Vec<Offer> {
    let sections = merge_request_poller::view(cx).sections;
    let is_key = |request: &&MergeRequest| (request.project_id, request.iid) == key;
    let mine = sections.mine.iter().any(|request| is_key(&request));
    let Some(request) = sections.requests().find(is_key) else {
        return Vec::new();
    };
    let settings = settings_file::settings(cx);
    let agent = settings.prompt_agent();
    let program = installed_program(agent, cx);
    let program = program.as_deref();
    settings
        .agent_prompts(mine, request)
        .into_iter()
        .map(|prompt| agent_prompt::offer(prompt, mine, request, agent, program, cfg!(windows)))
        .collect()
}

/// What A runs on merge request `key`: the first of its [`offers`].
pub(crate) fn first_offer(key: Key, cx: &App) -> Option<Offer> {
    offers(key, cx).into_iter().next()
}

/// The run to start; none when it can't, a toast saying why: a warning for an agent not found, an
/// error for a refused prompt.
pub(crate) fn run_or_say_why(
    run: Result<AgentRun, RunProblem>,
    window: &mut Window,
    cx: &mut App,
) -> Option<AgentRun> {
    let problem = match run {
        Ok(run) => return Some(run),
        Err(problem) => problem,
    };
    let toast = match &problem {
        RunProblem::NotFound(_) => Notification::warning(problem.text()),
        RunProblem::Refused(_) => Notification::error(problem.text()),
    };
    window.push_notification(toast, cx);
    None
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
    let not_found = offer.agent_missing();
    let run = offer.run;
    PopupMenuItem::new(offer.label)
        .disabled(not_found)
        .on_click(move |_, window, cx| {
            let run = run.clone();
            let _ = page.update(cx, |page, cx| page.start_run(run, window, cx));
        })
}

impl MergeRequestsPage {
    /// A: run the first prompt offered on the selected merge request; nothing without one.
    pub(super) fn run_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(key) = self.selected else {
            return;
        };
        let Some(offer) = first_offer(key, cx) else {
            return;
        };
        self.start_run(offer.run, window, cx);
    }

    /// Ask the workspace to open the agent's tab, or say why it can't.
    fn start_run(
        &mut self,
        run: Result<AgentRun, RunProblem>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(run) = run_or_say_why(run, window, cx) {
            cx.emit(MergeRequestsPageEvent::RunAgent(run));
        }
    }
}
