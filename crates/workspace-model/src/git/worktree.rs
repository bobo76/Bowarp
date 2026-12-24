//! A git worktree of its own for a merge request an agent runs on (docs/ux-decisions.md "Merge
//! Requests page", "Run in a separate worktree"): `mr-<iid>` in a folder beside the main working
//! tree, holding the merge request's head without a branch, or the user's own branch. A second run
//! reuses it, brought up to date; once the merge request ended, it is removed (`removal`). Nothing
//! is ever forced, stashed, reset or discarded: what would need it is refused with the reason.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use std::{fs, io};

use super::actions::locate;
use super::branches::{SwitchPlan, switch_branch};
use super::checkout::{
    IgnoredFiles, KEEP_IGNORED, check_out_fetched, fast_forward, fetch, fetch_branch, plan_fetched,
    remote_reference,
};
use super::native_separators;
use super::runner::{Access, GitError, execute, run_git};
use super::status::read_status;

pub use self::removal::{
    Kept, Removed, UnsavedWork, check_removable, is_in_worktree, partly_removed_text,
    remove_worktree,
};

mod removal;

/// Added to the main working tree's name for the folder holding the worktrees.
const FOLDER_SUFFIX: &str = "-worktrees";
/// Where the app keeps its own references: not `refs/remotes`, which the branch picker lists.
const APP_REFS: &str = "refs/agent-workspace/merge-requests";
/// The file in a worktree's own git folder saying the app made it, for the merge request whose
/// number is in it. It goes with the worktree, so one of the user's own made there later has none.
const MARK: &str = "agent-workspace-merge-request";
/// How long each quick read or reference change waits for `git`.
const QUICK_TIMEOUT: Duration = Duration::from_secs(10);

/// What a merge request's worktree has checked out.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WorktreeSource {
    /// Its head as GitLab keeps it (forks too), detached: no local branch is made.
    Head,
    /// The user's own source branch of `origin`, as a local branch: its agent commits and pushes.
    Branch(String),
}

/// How getting a worktree ready went.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Preparation {
    /// The worktree was made now, even when something failed after that.
    pub made: bool,
    /// Where it stands, or why it can't be used, for the user.
    pub ended: Result<Readiness, String>,
}

impl Preparation {
    fn unmade(ended: Result<Readiness, String>) -> Self {
        Self { made: false, ended }
    }
}

/// Where a merge request's worktree stands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Readiness {
    /// The tab can open in this folder.
    Open(PathBuf),
    /// It isn't at the merge request's current head: [`MergeRequestWorktree::update`] brings it
    /// there, once the user agreed to files changing under what is in use in it.
    Behind,
}

/// A merge request's worktree: where it is or will be, and what goes in it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MergeRequestWorktree {
    /// The top folder of the project's folder, where the shared git commands run.
    top: PathBuf,
    main: PathBuf,
    path: PathBuf,
    /// The project's folder in its working tree (empty: its top).
    subfolder: PathBuf,
    iid: u64,
    source: WorktreeSource,
    /// The repository's working trees when it was located.
    listed: Vec<ListedWorktree>,
}

/// One entry of `git worktree list`.
#[derive(Clone, Debug, PartialEq, Eq)]
struct ListedWorktree {
    path: PathBuf,
    /// The commit checked out, known also once the folder is gone; empty when git gives none.
    head: String,
    /// The full reference of the branch checked out, if any.
    branch: Option<String>,
    locked: bool,
}

impl MergeRequestWorktree {
    /// The worktree of merge request !`iid` for the repository holding `folder`, or why there can't
    /// be one. Changes nothing. Runs `git`, as all of these do: call them off the UI thread.
    pub fn locate(folder: &Path, iid: u64, source: WorktreeSource) -> Result<Self, String> {
        let not_found = || format!("{} is not in a git repository.", folder.display());
        let top = locate(folder).ok_or_else(not_found)?.root;
        let listed = list_worktrees(&top).map_err(|err| err.to_string())?;
        let main = main_of(&listed, &top);
        let path = merge_request_folder(&main, iid)
            .ok_or_else(|| format!("{} has no folder beside it.", main.display()))?;
        let subfolder = run_git(folder, &["rev-parse", "--show-prefix"], quick());
        Ok(Self {
            path,
            subfolder: subfolder
                .unwrap_or_default()
                .trim_end_matches(['\n', '\r', '/'])
                .into(),
            top,
            main,
            iid,
            source,
            listed,
        })
    }

    /// The worktree's folder, there or not.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The repository's main working tree, which the worktree's folder is beside.
    pub fn main(&self) -> &Path {
        &self.main
    }

    /// What it checks out, as a question names it.
    pub fn source_name(&self) -> String {
        match &self.source {
            WorktreeSource::Head => format!("!{}", self.iid),
            WorktreeSource::Branch(branch) => branch.clone(),
        }
    }

    /// Make the worktree, or see whether the one there is at the merge request's current head,
    /// fetched from `origin`. A branch already checked out in another working tree opens there as
    /// it is: git allows it only once, and that is where the user works on it.
    pub fn prepare(&self) -> Preparation {
        if let Some(elsewhere) = self.checked_out_elsewhere() {
            return Preparation::unmade(Ok(self.open_in(elsewhere)));
        }
        match self.is_there() {
            Err(reason) => Preparation::unmade(Err(reason)),
            Ok(true) => Preparation::unmade(self.look_at_existing()),
            Ok(false) => self.make(),
        }
    }

    /// Bring the worktree to the merge request's head fetched by [`Self::prepare`]: refused with
    /// uncommitted changes in it, commits only its detached HEAD holds, or an ignored file in the
    /// way.
    pub fn update(&self) -> Result<PathBuf, String> {
        self.refuse_uncommitted()?;
        self.refuse_own_commits()?;
        let updated = match &self.source {
            WorktreeSource::Head => self.switch_to_head(),
            WorktreeSource::Branch(branch) => {
                let checkout = check_out_fetched(&self.path, branch, IgnoredFiles::Keep);
                checkout.error.map_or(Ok(()), Err)
            }
        };
        // With the folder: git names the files in the way relative to it.
        updated.map_err(|err| {
            let path = self.path.display();
            format!(
                "Couldn't update the worktree of !{} in {path}: {err}",
                self.iid
            )
        })?;
        Ok(self.tab_folder(&self.path))
    }

    /// The other working tree a run opens in, if any: where the user's branch is checked out.
    pub fn opens_elsewhere(&self) -> Option<PathBuf> {
        self.checked_out_elsewhere().map(native)
    }

    /// The other working tree the user's branch is checked out in, if any.
    fn checked_out_elsewhere(&self) -> Option<&Path> {
        let WorktreeSource::Branch(branch) = &self.source else {
            return None;
        };
        let reference = local_reference(branch);
        self.listed
            .iter()
            .filter(|listed| listed.branch.as_deref() == Some(reference.as_str()))
            .map(|listed| listed.path.as_path())
            .find(|path| !same_folder(path, &self.path) && path.is_dir())
    }

    /// Whether the worktree is there; an error when something else is.
    fn is_there(&self) -> Result<bool, String> {
        if self.is_gone() {
            return Ok(false);
        }
        let top = locate(&self.path).map(|repo| repo.root);
        let is_top = top.is_some_and(|top| same_folder(&top, &self.path));
        let ours = common_git_dir(&self.top).zip(common_git_dir(&self.path));
        if is_top && ours.is_some_and(|(ours, its)| same_folder(&ours, &its)) {
            return Ok(true);
        }
        Err(format!(
            "{} exists and isn't a worktree of this repository: move it away.",
            self.path.display()
        ))
    }

    /// Whether nothing at all is where the worktree goes.
    fn is_gone(&self) -> bool {
        let there = fs::symlink_metadata(&self.path);
        there.is_err_and(|err| err.kind() == io::ErrorKind::NotFound)
    }

    /// Fetch, then see whether the worktree there is at what was fetched.
    fn look_at_existing(&self) -> Result<Readiness, String> {
        self.fetch()?;
        if !self.is_current()? {
            return Ok(Readiness::Behind);
        }
        if self.source == WorktreeSource::Head {
            self.remember_head(&self.fetched_head()?)?;
        }
        Ok(self.open_in(&self.path))
    }

    /// Whether the worktree has the source checked out with everything fetched in it.
    fn is_current(&self) -> Result<bool, String> {
        match &self.source {
            WorktreeSource::Head => Ok(commit_of(&self.path, "HEAD")? == self.fetched_head()?),
            WorktreeSource::Branch(branch) => {
                let on_it = checked_out_branch(&self.path) == Some(local_reference(branch));
                Ok(on_it && holds(&self.path, &remote_reference(branch)))
            }
        }
    }

    fn fetch(&self) -> Result<(), String> {
        match &self.source {
            WorktreeSource::Branch(branch) => fetch_branch(&self.top, branch),
            WorktreeSource::Head => {
                let iid = self.iid;
                let refspec = format!("+refs/merge-requests/{iid}/head:{}", self.fetched_ref());
                fetch(&self.top, &refspec)
                    .map_err(|err| format!("Couldn't fetch !{iid} from origin: {err}"))
            }
        }
    }

    /// Fetch and add the worktree.
    fn make(&self) -> Preparation {
        let args = match self.fetch().and_then(|()| self.add_args()) {
            Ok(args) => args,
            Err(reason) => return Preparation::unmade(Err(reason)),
        };
        let failed = |err: String| {
            Err(format!(
                "Couldn't make the worktree of !{}: {err}",
                self.iid
            ))
        };
        if let Err(reason) = self.forget_gone() {
            return Preparation::unmade(failed(reason));
        }
        if let Err(err) = switch_branch(&self.top, &args) {
            // A failing post-checkout hook fails the command, but the worktree is there.
            let made = self.is_there() == Ok(true);
            if made {
                self.mark_made();
            }
            return Preparation {
                made,
                ended: failed(err.to_string()),
            };
        }
        self.mark_made();
        let finished = self.finish_making();
        Preparation {
            made: true,
            ended: finished.map(|()| self.open_in(&self.path)),
        }
    }

    /// What `git` runs with to add the worktree: at the head fetched, or on the user's branch (a
    /// new one tracking `origin`'s when there is none).
    fn add_args(&self) -> Result<Vec<String>, String> {
        let path = self.path.to_str();
        let path = path.ok_or_else(|| format!("{} isn't Unicode.", self.path.display()))?;
        let args = |rest: &[&str]| {
            let add = ["worktree", "add", "--quiet"].iter().chain(rest);
            add.map(|arg| arg.to_string()).collect()
        };
        let WorktreeSource::Branch(branch) = &self.source else {
            return Ok(args(&["--detach", path, &self.fetched_head()?]));
        };
        let new_branch = matches!(
            plan_fetched(&self.top, branch)?,
            SwitchPlan::Run(switch) if switch.iter().any(|arg| arg == "--create")
        );
        if new_branch {
            let remote = remote_reference(branch);
            return Ok(args(&["--track", "-b", branch, path, &remote]));
        }
        Ok(args(&[path, branch]))
    }

    /// Mark the worktree just made as the app's; one left without the mark is never removed.
    fn mark_made(&self) {
        if let Some(mark) = mark_of(&self.path) {
            let _ = fs::write(mark, self.iid.to_string());
        }
    }

    /// Unregister the worktree whose folder is gone: git doesn't add another there else. Refused
    /// when that would lose commits: a detached HEAD goes with it.
    fn forget_gone(&self) -> Result<(), String> {
        // Listed again: `self.listed` is from before the fetch.
        let listed = list_worktrees(&self.top).map_err(|err| err.to_string())?;
        let registered = |listed: &&ListedWorktree| same_place(&listed.path, &self.path);
        let Some(gone) = listed.iter().find(registered) else {
            return Ok(());
        };
        let path = self.path.display();
        // `git worktree remove` deletes a folder that is there.
        if !self.is_gone() {
            return Err(format!("{path} is there again. Run again to use it."));
        }
        let head = &gone.head;
        if gone.branch.is_none() && self.has_own_commits(&self.top, head)? {
            return Err(format!(
                "its folder {path} is gone, and it had commits that aren't pushed. Put the folder \
                 back, or keep them with \"git branch <name> {head}\" in {}, then run again.",
                self.main.display()
            ));
        }
        let path = self.path.to_string_lossy();
        write(&self.top, &["worktree", "remove", &path]).map_err(|err| err.to_string())
    }

    /// Whether `commit`, seen from the working tree at `top`, has commits that are on no branch or
    /// remote, nor in what was fetched, nor in the head the app last put in the worktree (an
    /// author's rebase takes that one off the remotes).
    fn has_own_commits(&self, top: &Path, commit: &str) -> Result<bool, String> {
        let known = [self.put_there_ref(), self.fetched_ref()];
        let known = known
            .iter()
            .filter(|name| commit_of(&self.top, name).is_ok());
        let mut args = vec!["rev-list", "--max-count=1", commit, "--not"];
        args.extend(["--branches", "--remotes"]);
        args.extend(known.map(String::as_str));
        let own = read(top, &args).map_err(|err| err.to_string())?;
        Ok(!own.is_empty())
    }

    /// Remember the head put there, or bring an existing local branch up to date.
    fn finish_making(&self) -> Result<(), String> {
        match &self.source {
            WorktreeSource::Head => self.remember_head(&commit_of(&self.path, "HEAD")?),
            WorktreeSource::Branch(branch) => {
                let checkout = fast_forward(&self.path, branch, IgnoredFiles::Keep);
                checkout.error.map_or(Ok(()), Err)
            }
        }
    }

    fn refuse_uncommitted(&self) -> Result<(), String> {
        let status = read_status(&self.path).map_err(|err| err.to_string())?;
        if status.files.is_empty() {
            return Ok(());
        }
        Err(format!(
            "The worktree of !{} has uncommitted changes: commit or discard them in {}, then run \
             again.",
            self.iid,
            self.path.display()
        ))
    }

    /// Refuse to leave a detached HEAD with commits nothing else holds.
    fn refuse_own_commits(&self) -> Result<(), String> {
        if checked_out_branch(&self.path).is_some() {
            return Ok(());
        }
        if !self.has_own_commits(&self.path, "HEAD")? {
            return Ok(());
        }
        Err(format!(
            "The worktree of !{} has commits that aren't pushed: push them, or put them on a \
             branch, in {}, then run again.",
            self.iid,
            self.path.display()
        ))
    }

    /// Move the detached worktree to the head fetched, then remember it.
    fn switch_to_head(&self) -> Result<(), String> {
        let head = self.fetched_head()?;
        let args = ["switch", KEEP_IGNORED, "--detach", &head].map(str::to_string);
        switch_branch(&self.path, &args).map_err(|err| err.to_string())?;
        self.remember_head(&head)
    }

    fn fetched_head(&self) -> Result<String, String> {
        commit_of(&self.top, &self.fetched_ref())
    }

    /// Record `commit` as the one the app put in the worktree: only once it is checked out.
    fn remember_head(&self, commit: &str) -> Result<(), String> {
        write(&self.top, &["update-ref", &self.put_there_ref(), commit])
            .map_err(|err| err.to_string())
    }

    /// The merge request's head as last fetched.
    fn fetched_ref(&self) -> String {
        format!("{APP_REFS}/{}/head", self.iid)
    }

    /// The commit the app last put in the worktree.
    fn put_there_ref(&self) -> String {
        format!("{APP_REFS}/{}/worktree", self.iid)
    }

    fn open_in(&self, tree: &Path) -> Readiness {
        Readiness::Open(self.tab_folder(tree))
    }

    /// The project's subfolder in working tree `tree` when it has it, else its top.
    fn tab_folder(&self, tree: &Path) -> PathBuf {
        let folder = tree.join(&self.subfolder);
        if self.subfolder.as_os_str().is_empty() || !folder.is_dir() {
            return native(tree);
        }
        native(&folder)
    }
}

/// The folder beside main working tree `main` that holds its merge requests' worktrees; `None` for
/// one with no folder beside it (a drive's root).
pub fn worktrees_folder(main: &Path) -> Option<PathBuf> {
    let mut name = main.file_name()?.to_os_string();
    name.push(FOLDER_SUFFIX);
    Some(native(&main.with_file_name(name)))
}

/// Where the worktree of merge request !`iid` goes beside main working tree `main`.
fn merge_request_folder(main: &Path, iid: u64) -> Option<PathBuf> {
    Some(worktrees_folder(main)?.join(format!("mr-{iid}")))
}

/// The main working tree of the repository whose working tree is at `top` (`top` itself unless it
/// is a linked worktree). Runs `git`: call it off the UI thread.
pub fn main_working_tree(top: &Path) -> PathBuf {
    list_worktrees(top).map_or_else(|_| top.to_path_buf(), |listed| main_of(&listed, top))
}

/// The main working tree among those `listed` from the one at `top`: the first.
fn main_of(listed: &[ListedWorktree], top: &Path) -> PathBuf {
    let first = listed.first().map(|first| first.path.as_path());
    match first.filter(|first| !same_folder(first, top)) {
        // As git prints a top folder, which the tabs' are compared with (a bare one has none).
        Some(first) => locate(first).map_or_else(|| first.to_path_buf(), |repo| repo.root),
        None => top.to_path_buf(),
    }
}

/// The working trees of the repository of the one at `top`, the main one first.
fn list_worktrees(top: &Path) -> Result<Vec<ListedWorktree>, GitError> {
    let mut listed = parse_worktrees(&read(top, &["worktree", "list", "--porcelain"])?);
    // A submodule's (or another separate git folder's) main working tree is listed as that git
    // folder, so the one at `top` isn't there.
    if !listed.iter().any(|entry| same_folder(&entry.path, top))
        && let Some(first) = listed.first_mut()
    {
        first.path = top.to_path_buf();
    }
    Ok(listed)
}

/// `git worktree list --porcelain`: one block of lines per working tree, its path first.
fn parse_worktrees(output: &str) -> Vec<ListedWorktree> {
    let mut listed: Vec<ListedWorktree> = Vec::new();
    for line in output.lines() {
        if let Some(path) = line.strip_prefix("worktree ") {
            listed.push(ListedWorktree {
                path: path.into(),
                head: String::new(),
                branch: None,
                locked: false,
            });
            continue;
        }
        let Some(last) = listed.last_mut() else {
            continue;
        };
        if let Some(head) = line.strip_prefix("HEAD ") {
            last.head = head.to_string();
        } else if let Some(branch) = line.strip_prefix("branch ") {
            last.branch = Some(branch.to_string());
        } else if line == "locked" || line.starts_with("locked ") {
            last.locked = true;
        }
    }
    listed
}

/// Where the worktree at `path` has its [`MARK`], made or not.
fn mark_of(path: &Path) -> Option<PathBuf> {
    Some(locate(path)?.git_dir.join(MARK))
}

/// The git folder all of a repository's working trees share, for the one at `top`.
fn common_git_dir(top: &Path) -> Option<PathBuf> {
    let printed = run_git(top, &["rev-parse", "--git-common-dir"], quick())?;
    // Relative to `top` in the main working tree.
    Some(top.join(printed.trim_end_matches(['\n', '\r'])))
}

/// The full reference of the branch checked out at `top`; `None` when HEAD is detached.
fn checked_out_branch(top: &Path) -> Option<String> {
    let printed = run_git(top, &["symbolic-ref", "--quiet", "HEAD"], quick())?;
    Some(printed.trim().to_string())
}

fn local_reference(branch: &str) -> String {
    format!("refs/heads/{branch}")
}

/// The commit `reference` points at, seen from the working tree at `top`.
fn commit_of(top: &Path, reference: &str) -> Result<String, String> {
    let commit = format!("{reference}^{{commit}}");
    let printed = read(top, &["rev-parse", "--verify", "--quiet", &commit]);
    let printed = printed.map_err(|err| format!("{reference} can't be read: {err}"))?;
    Ok(printed.trim().to_string())
}

/// Whether HEAD at `top` contains `reference`.
fn holds(top: &Path, reference: &str) -> bool {
    read(top, &["merge-base", "--is-ancestor", reference, "HEAD"]).is_ok()
}

/// Whether `a` and `b` are the same folder: as written (either separator on Windows), else once
/// resolved (a link, another case, a short name).
fn same_folder(a: &Path, b: &Path) -> bool {
    a == b || matches!((fs::canonicalize(a), fs::canonicalize(b)), (Ok(a), Ok(b)) if a == b)
}

/// [`same_folder`], also when the folder itself is gone: the same name in the same folder.
fn same_place(a: &Path, b: &Path) -> bool {
    if same_folder(a, b) {
        return true;
    }
    let parents = a.parent().zip(b.parent());
    a.file_name() == b.file_name() && parents.is_some_and(|(a, b)| same_place(a, b))
}

/// `path` with the platform's separators only.
fn native(path: &Path) -> PathBuf {
    path.to_str().map_or_else(
        || path.to_path_buf(),
        |text| native_separators(text, cfg!(windows)).into(),
    )
}

fn quick() -> Instant {
    Instant::now() + QUICK_TIMEOUT
}

fn read(top: &Path, args: &[&str]) -> Result<String, GitError> {
    let printed = execute(top, args, None, Access::Read, quick())?.into_result()?;
    Ok(String::from_utf8_lossy(&printed).into_owned())
}

/// Run a quick command that changes only references or git's list of worktrees.
fn write(top: &Path, args: &[&str]) -> Result<(), GitError> {
    execute(top, args, None, Access::Write, quick())?.into_result()?;
    Ok(())
}

#[cfg(test)]
mod tests;
