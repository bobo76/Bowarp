//! Checking out a merge request's source branch in its project's folder before an agent runs
//! there (docs/ux-decisions.md "Merge Requests page", the checkout entry): the branch is
//! fetched from `origin` without any credential prompt, then switched to as the branch picker
//! does (a new local branch tracking it, else the existing one), then fast-forwarded. A working
//! tree with changes is refused: nothing is ever stashed or discarded.

use std::path::Path;
use std::time::{Duration, Instant};

use super::branches::{
    BranchChoice, RemoteBranch, SwitchPlan, read_branches, switch_blocker, switch_branch,
    switch_plan,
};
use super::runner::{Access, GitError, execute, execute_with_env, run_git};
use super::status::read_status;

/// The remote a merge request's branch is fetched from.
const REMOTE: &str = "origin";
/// How long a fetch may take before it is stopped (a fetch stopped halfway changes nothing).
const FETCH_TIMEOUT: Duration = Duration::from_secs(60);
/// How long reading the ssh command from git's config waits.
const CONFIG_TIMEOUT: Duration = Duration::from_secs(10);
/// A fast-forward is never stopped, as a switch isn't; this keeps the arithmetic finite.
const MERGE_DEADLINE: Duration = Duration::from_secs(7 * 24 * 60 * 60);
/// Characters git refuses in a branch name, besides control characters and spaces.
const REFUSED_IN_BRANCH: [char; 7] = [':', '~', '^', '?', '*', '[', '\\'];

/// How a checkout went.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Checkout {
    /// `git switch` or `git merge` ran: the working tree may have changed, even on failure.
    pub ran: bool,
    /// Why the branch isn't checked out, for the user; `None` once it is.
    pub error: Option<String>,
}

/// The option of `git switch` and `git merge` for [`IgnoredFiles::Keep`].
pub(super) const KEEP_IGNORED: &str = "--no-overwrite-ignore";

/// What a checkout does with an ignored file when the branch tracks one of that name.
#[derive(Clone, Copy)]
pub(super) enum IgnoredFiles {
    /// Git's default: the branch's file replaces it.
    Overwrite,
    /// Git refuses, naming the file.
    Keep,
}

impl IgnoredFiles {
    fn option(self) -> Option<&'static str> {
        match self {
            Self::Overwrite => None,
            Self::Keep => Some(KEEP_IGNORED),
        }
    }
}

impl Checkout {
    fn refused(reason: String) -> Self {
        Self {
            ran: false,
            error: Some(reason),
        }
    }
}

/// Check `branch` of `origin` out in the working tree at `root` and bring it up to date.
/// Runs `git` (a fetch over the network): call it off the UI thread.
pub fn check_out_branch(root: &Path, branch: &str) -> Checkout {
    if !is_branch_name(branch) {
        return Checkout::refused(format!("\"{branch}\" is not a branch name git accepts."));
    }
    if let Some(reason) = tree_blocker(root) {
        return Checkout::refused(reason);
    }
    if let Err(reason) = fetch_branch(root, branch) {
        return Checkout::refused(reason);
    }
    check_out_fetched(root, branch, IgnoredFiles::Overwrite)
}

/// [`check_out_branch`] once `branch` is fetched, in a working tree known to have no changes.
pub(super) fn check_out_fetched(root: &Path, branch: &str, ignored: IgnoredFiles) -> Checkout {
    match plan_fetched(root, branch) {
        Err(reason) => Checkout::refused(reason),
        Ok(SwitchPlan::Run(args)) => switch_then_fast_forward(root, branch, args, ignored),
        Ok(_) => fast_forward(root, branch, ignored),
    }
}

/// How the working tree at `root` gets to fetched `branch`, or why it can't (never
/// [`SwitchPlan::Refuse`]): a local branch of that name tracking something else, or diverged.
pub(super) fn plan_fetched(root: &Path, branch: &str) -> Result<SwitchPlan, String> {
    let branches = read_branches(root).map_err(|err| err.to_string())?;
    let plan = switch_plan(&branches, &BranchChoice::Remote(origin_branch(branch)));
    if matches!(plan, SwitchPlan::Refuse(_)) {
        return Err(format!(
            "A local branch \"{branch}\" already exists and doesn't track {REMOTE}/{branch}: \
             rename it, or check the merge request out yourself."
        ));
    }
    if diverged(root, branch) {
        return Err(format!(
            "{branch} has diverged from {REMOTE}/{branch}: it can't be fast-forwarded, so it \
             wasn't switched to. Rebase or reset it yourself, or check the merge request out \
             yourself."
        ));
    }
    Ok(plan)
}

/// Whether local `branch` exists and neither it nor `origin/<branch>` contains the other: a
/// fast-forward would fail. A check git can't answer counts as not diverged (the fast-forward
/// then reports its own error).
fn diverged(root: &Path, branch: &str) -> bool {
    let local = format!("refs/heads/{branch}");
    let remote = remote_reference(branch);
    let succeeds = |args: &[&str]| {
        let deadline = Instant::now() + CONFIG_TIMEOUT;
        let output = execute(root, args, None, Access::Read, deadline);
        output.map(|output| output.status.success())
    };
    let exists = succeeds(&["rev-parse", "--verify", "--quiet", &local]);
    let behind = succeeds(&["merge-base", "--is-ancestor", &local, &remote]);
    let ahead = succeeds(&["merge-base", "--is-ancestor", &remote, &local]);
    matches!((exists, behind, ahead), (Ok(true), Ok(false), Ok(false)))
}

/// Why the working tree at `root` can't switch branches now, if it can't.
pub fn tree_blocker(root: &Path) -> Option<String> {
    match read_status(root) {
        Ok(status) => switch_blocker(&status),
        Err(err) => Some(err.to_string()),
    }
}

/// Whether git takes `name` as a branch to fetch: no option-like start, no refspec or
/// pattern character, no `..`, no empty or dot-led part.
pub fn is_branch_name(name: &str) -> bool {
    let bad_char = |c: char| c.is_control() || c.is_whitespace() || REFUSED_IN_BRANCH.contains(&c);
    let bad_part = |part: &str| part.is_empty() || part.starts_with('.') || part.ends_with(".lock");
    !name.starts_with('-')
        && !name.ends_with('.')
        && !name.contains("..")
        && !name.contains("@{")
        && !name.chars().any(bad_char)
        && !name.split('/').any(bad_part)
}

/// `origin/<branch>` as the branch picker lists it.
fn origin_branch(branch: &str) -> RemoteBranch {
    RemoteBranch {
        name: format!("{REMOTE}/{branch}"),
        reference: remote_reference(branch),
        branch: branch.to_string(),
    }
}

/// Fetch `branch` of `origin` into `refs/remotes/origin/<branch>`, or why it couldn't.
pub(super) fn fetch_branch(root: &Path, branch: &str) -> Result<(), String> {
    let refspec = format!("+refs/heads/{branch}:{}", remote_reference(branch));
    fetch(root, &refspec).map_err(|err| format!("Couldn't fetch {branch} from {REMOTE}: {err}"))
}

/// The remote-tracking reference of `origin`'s `branch`.
pub(super) fn remote_reference(branch: &str) -> String {
    format!("refs/remotes/{REMOTE}/{branch}")
}

/// Fetch `refspec` from `origin`, failing rather than asking for a password or passphrase.
pub(super) fn fetch(root: &Path, refspec: &str) -> Result<(), GitError> {
    let args = ["fetch", "--no-tags", "--quiet", REMOTE, refspec];
    let deadline = Instant::now() + FETCH_TIMEOUT;
    let env = fetch_env(root);
    execute_with_env(root, &args, &env, Access::Write, deadline)?.into_result()?;
    Ok(())
}

/// What a fetch runs with: no askpass program (git's own, ssh's or Git Credential Manager's
/// window), and ssh in batch mode, keeping the user's own ssh command.
fn fetch_env(root: &Path) -> Vec<(&'static str, String)> {
    let mut env = vec![
        ("GIT_ASKPASS", String::new()),
        ("SSH_ASKPASS_REQUIRE", "never".to_string()),
        ("GCM_INTERACTIVE", "never".to_string()),
    ];
    if let Some(command) = ssh_command(root) {
        env.push(("GIT_SSH_COMMAND", command));
    }
    env
}

/// The ssh command git would run (`GIT_SSH_COMMAND`, else `core.sshCommand`, else `ssh`) in
/// batch mode; `None` when only `GIT_SSH` names a program, which takes no options.
fn ssh_command(root: &Path) -> Option<String> {
    let from_env = std::env::var("GIT_SSH_COMMAND").ok();
    let configured = from_env
        .filter(|command| !command.trim().is_empty())
        .or_else(|| {
            let deadline = Instant::now() + CONFIG_TIMEOUT;
            run_git(root, &["config", "--get", "core.sshCommand"], deadline)
        });
    if configured.is_none() && std::env::var_os("GIT_SSH").is_some() {
        return None;
    }
    Some(batch_mode(configured.as_deref()))
}

/// `command` (`ssh` when `None`) with batch mode on: no prompt of any kind (`-batch` for PuTTY's
/// plink, which has no `-o`).
fn batch_mode(command: Option<&str>) -> String {
    let command = command.map_or("ssh", str::trim);
    match ssh_program(command).as_str() {
        "plink" => format!("{command} -batch"),
        // Git adds TortoisePlink's own `-batch`.
        "tortoiseplink" => command.to_string(),
        _ => format!("{command} -o BatchMode=yes"),
    }
}

/// The program of an ssh command, lowercased, without its folder and `.exe`.
fn ssh_program(command: &str) -> String {
    let program = match command.strip_prefix(['"', '\'']) {
        Some(quoted) => quoted.split(['"', '\'']).next(),
        None => command.split_whitespace().next(),
    };
    let name = program.unwrap_or_default().rsplit(['/', '\\']).next();
    let name = name.unwrap_or_default().to_ascii_lowercase();
    name.trim_end_matches(".exe").to_string()
}

/// Run a switch, then fast-forward the branch it checked out.
fn switch_then_fast_forward(
    root: &Path,
    branch: &str,
    mut args: Vec<String>,
    ignored: IgnoredFiles,
) -> Checkout {
    // Right after `switch`: a branch name may follow a `--`.
    args.splice(1..1, ignored.option().map(str::to_string));
    match switch_branch(root, &args) {
        Ok(_) => fast_forward(root, branch, ignored),
        Err(err) => Checkout {
            ran: true,
            error: Some(err.to_string()),
        },
    }
}

/// Fast-forward the checked-out `branch` to `origin/<branch>`; nothing when it is up to date
/// or ahead.
pub(super) fn fast_forward(root: &Path, branch: &str, ignored: IgnoredFiles) -> Checkout {
    let target = remote_reference(branch);
    let mut args = vec!["merge", "--ff-only", "--quiet"];
    args.extend(ignored.option());
    args.push(&target);
    let deadline = Instant::now() + MERGE_DEADLINE;
    let merged = execute(root, &args, None, Access::Write, deadline);
    let error = merged.and_then(|output| output.into_result()).err();
    let error =
        error.map(|err| format!("{branch} couldn't be fast-forwarded to {REMOTE}/{branch}: {err}"));
    Checkout { ran: true, error }
}

#[cfg(test)]
pub(super) mod tests;
