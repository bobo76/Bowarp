//! Starting an agent on a merge request (docs/ux-decisions.md "Merge Requests page", the
//! Agent prompts entries): the user's prompts for where it stands (`PromptSlot`, set in
//! Settings → Merge Requests) with `{iid}`, `{url}`, `{project}` and `{branch}` filled in,
//! and the agent to run it. The prompt goes to the agent as a launch argument
//! ([`crate::AgentId::prompt_args`]), never through a shell, so the values GitLab sends are
//! only checked for what would still break it: control characters, a leading `-` (an option)
//! and, for an agent started through a Windows `.cmd`/`.bat` script, cmd.exe's characters.

use std::path::Path;

use super::merge_requests::MergeRequest;
use super::merge_status::MergeJob;
use super::review_state::ReviewState;
use crate::git::WorktreeSource;
use crate::{AgentId, git};

#[cfg(test)]
mod tests;

/// The longest prompt a menu item shows whole; a longer one is cut with an ellipsis.
const MENU_PROMPT_CHARS: usize = 60;
/// What cmd.exe interprets in a `.cmd`/`.bat` script's arguments (`%*`), quoted or not.
const CMD_CHARACTERS: &str = "\"%&<>^|";
/// Extensions of the scripts Windows starts through cmd.exe.
const CMD_SCRIPTS: [&str; 2] = ["cmd", "bat"];

/// Where a merge request can have a prompt, by section: where the next move is the user's. Several
/// can apply to one of the user's own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PromptSlot {
    /// Mine: N threads to address.
    MineThreads,
    /// Mine: conflicts, or a rebase needed.
    MineConflicts,
    /// Mine: the last pipeline failed.
    MinePipeline,
    /// Mine: ready to merge.
    MineReady,
    /// To review: Waiting for review.
    ReviewWaiting,
    /// To review: To re-check.
    ReviewRecheck,
    /// To review: Reviewed by others.
    ReviewOthers,
}

impl PromptSlot {
    /// In the settings' order, which is also the order they are offered in.
    pub const ALL: [Self; 7] = [
        Self::MineThreads,
        Self::MineConflicts,
        Self::MinePipeline,
        Self::MineReady,
        Self::ReviewWaiting,
        Self::ReviewRecheck,
        Self::ReviewOthers,
    ];

    /// The slots of `request` as listed in Mine (`mine`) or To review, in the order of
    /// [`Self::ALL`]; its merge can need the user while its review waits on others or isn't known.
    pub fn of(mine: bool, request: &MergeRequest) -> impl Iterator<Item = Self> {
        Self::ALL
            .into_iter()
            .filter(move |slot| slot.is_mine() == mine && slot.applies(request))
    }

    fn is_mine(self) -> bool {
        matches!(
            self,
            Self::MineThreads | Self::MineConflicts | Self::MinePipeline | Self::MineReady
        )
    }

    /// Whether `request`, in the slot's section, is where the slot says.
    fn applies(self, request: &MergeRequest) -> bool {
        let has_job = |job| {
            let merge = request.merge.as_ref();
            merge.is_some_and(|merge| merge.jobs.contains(&job))
        };
        match self {
            Self::MineThreads => matches!(request.review, ReviewState::ThreadsToAddress(_)),
            Self::MineConflicts => has_job(MergeJob::SolveConflicts),
            Self::MinePipeline => has_job(MergeJob::FixPipeline),
            Self::MineReady => has_job(MergeJob::Merge),
            Self::ReviewWaiting => request.review == ReviewState::WaitingForReview,
            Self::ReviewRecheck => request.review == ReviewState::ToRecheck,
            Self::ReviewOthers => request.review == ReviewState::ReviewedByOthers,
        }
    }

    /// The settings row's title: the row's label text (without Mine's count).
    pub fn title(self) -> &'static str {
        match self {
            Self::MineThreads => "Threads to address",
            Self::MineConflicts => "Conflicts or rebase needed",
            Self::MinePipeline => "Pipeline failed",
            Self::MineReady => "Ready to merge",
            Self::ReviewWaiting => "Waiting for review",
            Self::ReviewRecheck => "To re-check",
            Self::ReviewOthers => "Reviewed by others",
        }
    }

    /// The settings row's description: which merge requests the prompt runs on.
    pub fn description(self) -> &'static str {
        match self {
            Self::MineThreads => "Mine: your merge requests with threads to address.",
            Self::MineConflicts => {
                "Mine: your merge requests that conflict with their target branch or need a rebase."
            }
            Self::MinePipeline => "Mine: your merge requests whose last pipeline failed.",
            Self::MineReady => "Mine: your merge requests GitLab says can be merged.",
            Self::ReviewWaiting => {
                "To review: merge requests nobody reviewed yet, or waiting on you as a reviewer."
            }
            Self::ReviewRecheck => {
                "To review: merge requests whose author moved since your review."
            }
            Self::ReviewOthers => {
                "To review: merge requests others reviewed, you didn't and aren't a reviewer of."
            }
        }
    }

    /// The settings row's placeholder: an example using the variables.
    pub fn placeholder(self) -> &'static str {
        match self {
            Self::MineThreads => "Address the open threads of {url}",
            Self::MineConflicts => "Rebase {branch} on its target branch and solve the conflicts",
            Self::MinePipeline => "Find why the pipeline of {url} failed and fix it",
            Self::MineReady => "Write the squash commit message of {url}",
            Self::ReviewWaiting | Self::ReviewOthers => "/gitlab-mr-review !{iid}",
            Self::ReviewRecheck => "Re-check !{iid} on {branch}",
        }
    }
}

/// Why a filled-in prompt isn't run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// A value (`{branch}`…) or the prompt itself holds a control character.
    ControlCharacter(&'static str),
    /// It starts with `-`: the agent would read it as an option.
    Option,
    /// It is empty once filled in (or only whitespace).
    Empty,
    /// The agent starts through a cmd.exe script and the prompt holds these characters.
    CmdCharacters(String),
}

impl Refusal {
    /// The error toast's words.
    pub fn text(&self) -> String {
        match self {
            Self::ControlCharacter(name) => {
                format!("Not run: {name} holds a control character.")
            }
            Self::Option => "Not run: the prompt starts with -, an option to the agent.".to_owned(),
            Self::Empty => "Not run: the prompt is empty for this merge request.".to_owned(),
            Self::CmdCharacters(found) => format!(
                "Not run: the agent starts through a Windows .cmd script, and cmd.exe would \
                 interpret {found} in the prompt."
            ),
        }
    }
}

/// `template` (a prompt as set) with the merge request's values in place of its variables;
/// a variable not known stays as written. Refused when a value or the prompt holds a control
/// character, when it starts with `-` or when it is empty once filled in.
pub fn fill(template: &str, request: &MergeRequest) -> Result<String, Refusal> {
    let values = variables(request);
    if let Some((name, _)) = values.iter().find(|(_, value)| has_control(value)) {
        return Err(Refusal::ControlCharacter(name));
    }
    if has_control(template) {
        return Err(Refusal::ControlCharacter("the prompt"));
    }
    let prompt = substitute(template.trim(), &values).trim().to_owned();
    if prompt.is_empty() {
        return Err(Refusal::Empty);
    }
    if prompt.starts_with('-') {
        return Err(Refusal::Option);
    }
    Ok(prompt)
}

/// The variables and their values for `request`.
fn variables(request: &MergeRequest) -> [(&'static str, String); 4] {
    [
        ("{iid}", request.iid.to_string()),
        ("{url}", request.web_url.clone()),
        ("{project}", request.project_path.clone()),
        ("{branch}", request.source_branch.clone()),
    ]
}

fn has_control(text: &str) -> bool {
    text.chars().any(char::is_control)
}

/// `template` with each variable replaced in one pass: a value holding a variable's name
/// stays as it is.
fn substitute(template: &str, values: &[(&'static str, String)]) -> String {
    let mut filled = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(start) = rest.find('{') {
        filled.push_str(&rest[..start]);
        let tail = &rest[start..];
        let known = values.iter().find(|(name, _)| tail.starts_with(name));
        let (text, skip) = known.map_or(("{", 1), |(name, value)| (value.as_str(), name.len()));
        filled.push_str(text);
        rest = &tail[skip..];
    }
    filled.push_str(rest);
    filled
}

/// The cmd.exe characters in `prompt` when `program` is a script Windows (`windows`) starts
/// through cmd.exe (Copilot CLI installed by npm); none otherwise.
pub fn cmd_refusal(prompt: &str, program: &str, windows: bool) -> Option<Refusal> {
    if !windows || !starts_through_cmd(program) {
        return None;
    }
    let found: Vec<String> = CMD_CHARACTERS
        .chars()
        .filter(|&character| prompt.contains(character))
        .map(String::from)
        .collect();
    if found.is_empty() {
        return None;
    }
    Some(Refusal::CmdCharacters(found.join(" ")))
}

/// Whether Windows starts `program` through cmd.exe (a `.cmd`/`.bat` script).
fn starts_through_cmd(program: &str) -> bool {
    Path::new(program)
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            CMD_SCRIPTS
                .iter()
                .any(|script| extension.eq_ignore_ascii_case(script))
        })
}

/// What a run on a merge request starts: the agent, the filled-in prompt and the merge
/// request's project (its subscription may set the folder to run in), with what is checked out
/// first when the user asks for it: its source branch in that folder, or a worktree of its own.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AgentRun {
    pub agent: AgentId,
    pub prompt: String,
    pub project_id: u64,
    pub iid: u64,
    /// The merge request is the user's own.
    pub mine: bool,
    /// The merge request's source branch (empty when GitLab didn't send it).
    pub branch: String,
    /// The branch is in a fork, not on the project's `origin`.
    pub from_fork: bool,
}

impl AgentRun {
    /// Why its branch can't be checked out, known before running `git`: a fork's merge
    /// request, or no branch sent.
    pub fn checkout_refusal(&self) -> Option<String> {
        if self.from_fork {
            return Some(
                "This merge request comes from a fork: its branch isn't on the project's \
                 origin. Check it out yourself, or turn off \"Check out the merge request's \
                 branch first\" in Settings → Merge Requests."
                    .to_string(),
            );
        }
        if self.branch.is_empty() {
            return Some(
                "GitLab didn't send this merge request's branch: refresh the page and try again."
                    .to_string(),
            );
        }
        let branch = &self.branch;
        (!git::is_branch_name(branch))
            .then(|| format!("\"{branch}\" is not a branch name git accepts."))
    }

    /// What its worktree checks out: the user's own branch, which its agent commits to, else the
    /// merge request's head; an error when GitLab sent no branch git takes for the former.
    pub fn worktree_source(&self) -> Result<WorktreeSource, String> {
        if !self.mine || self.from_fork {
            return Ok(WorktreeSource::Head);
        }
        match self.checkout_refusal() {
            Some(reason) => Err(reason),
            None => Ok(WorktreeSource::Branch(self.branch.clone())),
        }
    }
}

/// Why a run can't start.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RunProblem {
    /// The agent isn't installed: the menu item is disabled, an alert's toast has no "Run", A
    /// warns.
    NotFound(AgentId),
    /// The prompt was refused: an error toast.
    Refused(Refusal),
}

impl RunProblem {
    /// The toast's words.
    pub fn text(&self) -> String {
        match self {
            Self::NotFound(agent) => format!(
                "{} not found: install it, or pick another agent in Settings → Merge Requests.",
                agent.label()
            ),
            Self::Refused(refusal) => refusal.text(),
        }
    }
}

/// A merge request's run as its menu offers it: the item's words and what it starts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Offer {
    pub label: String,
    pub run: Result<AgentRun, RunProblem>,
}

impl Offer {
    /// Whether nothing but a missing agent stops it: the menu item is disabled, the alert's toast
    /// has no "Run".
    pub fn agent_missing(&self) -> bool {
        matches!(self.run, Err(RunProblem::NotFound(_)))
    }
}

/// The run of `template` on `request`, listed in Mine (`mine`) or To review, with `agent`, found at
/// `program` (none: not installed) on a Windows machine or not (`windows`).
pub fn offer(
    template: &str,
    mine: bool,
    request: &MergeRequest,
    agent: AgentId,
    program: Option<&str>,
    windows: bool,
) -> Offer {
    let filled = fill(template, request);
    let shown = filled.as_deref().unwrap_or(template.trim()).to_owned();
    let run = filled.map_err(RunProblem::Refused).and_then(|prompt| {
        let program = program.ok_or(RunProblem::NotFound(agent))?;
        match cmd_refusal(&prompt, program, windows) {
            Some(refusal) => Err(RunProblem::Refused(refusal)),
            None => Ok(AgentRun {
                agent,
                prompt,
                project_id: request.project_id,
                iid: request.iid,
                mine,
                branch: request.source_branch.clone(),
                from_fork: request.from_fork,
            }),
        }
    });
    let label = menu_label(
        &shown,
        matches!(run, Err(RunProblem::NotFound(_))).then_some(agent),
    );
    Offer { label, run }
}

/// "Run <prompt>", the prompt cut with an ellipsis at the end when long, then "(<agent> not
/// found)" when `missing` names one.
pub fn menu_label(prompt: &str, missing: Option<AgentId>) -> String {
    let mut label = format!("Run {}", cut(prompt, MENU_PROMPT_CHARS));
    if let Some(agent) = missing {
        label.push_str(&format!(" ({} not found)", agent.label()));
    }
    label
}

/// `text` in at most `chars` characters, the last an ellipsis when cut.
fn cut(text: &str, chars: usize) -> String {
    if text.chars().count() <= chars {
        return text.to_owned();
    }
    let kept: String = text.chars().take(chars - 1).collect();
    format!("{kept}…")
}
