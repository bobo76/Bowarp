//! Removing a merge request's worktree once it is merged or closed (docs/ux-decisions.md "Merge
//! Requests page"): only one the app recorded, proven again from git to be that worktree, and only
//! while nothing in it would be lost but ignored files. Never forced; in doubt it is kept. Git goes
//! through Windows' junctions when it deletes, so the links to folders are taken out first.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Instant;
use std::{fs, io};

use super::{
    ListedWorktree, MergeRequestWorktree, WorktreeSource, checked_out_branch, list_worktrees,
    mark_of, merge_request_folder, read, same_folder, same_place, write,
};
use crate::git::actions::{WRITE_DEADLINE, locate};
use crate::git::runner::{Access, execute};
use crate::git::status::read_status;

/// What git keeps in a working tree's git folder while an operation in it isn't finished.
const IN_PROGRESS: [&str; 7] = [
    "rebase-merge",
    "rebase-apply",
    "sequencer",
    "MERGE_HEAD",
    "CHERRY_PICK_HEAD",
    "REVERT_HEAD",
    "BISECT_LOG",
];
/// `git ls-files -v`'s tag of a file whose changes `git status` skips (`--skip-worktree`).
const SKIP_WORKTREE_TAG: &str = "S";
/// The mode of a submodule in `git ls-files --stage`.
const SUBMODULE_MODE: &str = "160000";
/// The mode of a symbolic link in `git ls-files --stage`.
const LINK_MODE: &str = "120000";
/// What a repository's top folder holds: a folder, or a file in a linked worktree or a submodule.
const GIT_ENTRY: &str = ".git";

/// Why a worktree wasn't removed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kept {
    /// The user's work in it would be lost: they are told.
    Work(UnsavedWork),
    /// It couldn't be proven to be the app's own with nothing to lose, or git didn't remove it:
    /// why, for the log.
    Unsure(String),
}

/// Work that only the worktree holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnsavedWork {
    /// A rebase, merge, cherry-pick, revert or bisect.
    Operation,
    /// Untracked files included.
    Uncommitted,
    /// On a detached HEAD: a branch stays, with its commits.
    Unpushed,
    /// Another git repository, whose commits may be nowhere else.
    Repository,
}

/// How a removal went.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Removed {
    /// Nothing is left of it.
    Whole,
    /// Git no longer has it, but part of its folder is still there: a program was using it.
    Partly,
}

impl UnsavedWork {
    /// What the user is told of !`iid`'s worktree at `path`.
    pub fn text(self, iid: u64, path: &Path) -> String {
        let reason = match self {
            Self::Operation => "a rebase, merge or bisect isn't finished in it",
            Self::Uncommitted => "it has uncommitted changes",
            Self::Unpushed => "it has unpushed commits",
            Self::Repository => "another git repository is in it",
        };
        format!("Worktree of !{iid} kept: {reason} ({})", path.display())
    }
}

/// What the user is told, once, of !`iid`'s worktree at `path` removed [`Removed::Partly`].
pub fn partly_removed_text(iid: u64, path: &Path) -> String {
    format!(
        "Worktree of !{iid} only partly removed: a program was using it. Delete {} yourself.",
        path.display()
    )
}

/// Whether the worktree recorded at `path` for merge request !`iid` of the repository whose main
/// working tree is `main` can be removed now. Changes nothing. Runs `git`, as the removal does:
/// call them off the UI thread.
pub fn check_removable(main: &Path, path: &Path, iid: u64) -> Result<(), Kept> {
    let worktree = recorded(main, path, iid)?;
    if worktree.is_gone() {
        return Ok(());
    }
    worktree.refuse_loss().map(drop)
}

/// Remove that worktree, everything checked again first, with the app's references to it and the
/// folder of worktrees once empty. When its folder is gone, nothing is touched: the user may only
/// have renamed it, and its index and unpushed commits are in git's entry.
pub fn remove_worktree(main: &Path, path: &Path, iid: u64) -> Result<Removed, Kept> {
    let worktree = recorded(main, path, iid)?;
    if worktree.is_gone() {
        return Ok(Removed::Whole);
    }
    let links = worktree.refuse_loss()?;
    if cfg!(windows) {
        worktree.take_links_out(&links)?;
    }
    let removed = worktree.remove().map_err(Kept::Unsure)?;
    worktree.forget_references();
    worktree.remove_empty_parent();
    Ok(removed)
}

/// Whether `folder` is the worktree at `worktree` or in it. One that can't be resolved (a WSL
/// shell's path) is when it names the same two folders.
pub fn is_in_worktree(folder: &Path, worktree: &Path) -> bool {
    if let (Ok(folder), Ok(worktree)) = (fs::canonicalize(folder), fs::canonicalize(worktree)) {
        return folder.starts_with(worktree);
    }
    let names = |path: &Path| -> Vec<String> {
        let parts = path.components();
        parts
            .map(|part| part.as_os_str().to_string_lossy().to_lowercase())
            .collect()
    };
    let worktree = names(worktree);
    let last_two = &worktree[worktree.len().saturating_sub(2)..];
    names(folder).windows(2).any(|pair| pair == last_two)
}

/// The worktree of a record, which may be stale or edited by hand: refused unless `main` is a main
/// working tree and `path` is where the app puts !`iid`'s worktree beside it.
fn recorded(main: &Path, path: &Path, iid: u64) -> Result<MergeRequestWorktree, Kept> {
    if !main.is_absolute() || merge_request_folder(main, iid).as_deref() != Some(path) {
        let reason = format!("{} isn't where the app puts !{iid}", path.display());
        return Err(Kept::Unsure(reason));
    }
    let listed = list_worktrees(main).map_err(|err| Kept::Unsure(err.to_string()))?;
    let is_first = (listed.first()).is_some_and(|first| same_folder(&first.path, main));
    // A bare repository has no top folder.
    let is_top = locate(main).is_none_or(|repo| same_folder(&repo.root, main));
    if !is_first || !is_top {
        let reason = format!("{} isn't a main working tree", main.display());
        return Err(Kept::Unsure(reason));
    }
    Ok(MergeRequestWorktree {
        top: main.to_path_buf(),
        main: main.to_path_buf(),
        path: path.to_path_buf(),
        subfolder: Default::default(),
        iid,
        source: WorktreeSource::Head,
        listed,
    })
}

impl MergeRequestWorktree {
    /// Refuse unless it is the app's and removing it loses nothing but ignored files; gives the
    /// links to folders to take out first ([`Self::links_to_take_out`]).
    fn refuse_loss(&self) -> Result<Vec<PathBuf>, Kept> {
        self.refuse_not_ours().map_err(Kept::Unsure)?;
        self.refuse_work()?;
        // Last: it looks in every folder.
        self.links_to_take_out()
    }

    fn refuse_not_ours(&self) -> Result<(), String> {
        self.refuse_another_folder()?;
        self.refuse_unmarked()?;
        // Git refuses a locked one too, but only once the links went.
        if self.registered().is_some_and(|listed| listed.locked) {
            return Err("it is locked".to_string());
        }
        self.refuse_nested_worktree()
    }

    fn refuse_work(&self) -> Result<(), Kept> {
        if self.operation_in_progress().map_err(Kept::Unsure)? {
            return Err(Kept::Work(UnsavedWork::Operation));
        }
        let status = read_status(&self.path).map_err(|err| Kept::Unsure(err.to_string()))?;
        if !status.files.is_empty() {
            return Err(Kept::Work(UnsavedWork::Uncommitted));
        }
        self.refuse_hidden_changes().map_err(Kept::Unsure)?;
        self.refuse_own_references().map_err(Kept::Unsure)?;
        let detached = checked_out_branch(&self.path).is_none();
        if detached
            && self
                .has_own_commits(&self.path, "HEAD")
                .map_err(Kept::Unsure)?
        {
            return Err(Kept::Work(UnsavedWork::Unpushed));
        }
        Ok(())
    }

    /// Refuse a link, or a folder git doesn't list as a worktree of this repository: also what a
    /// removal that failed halfway left.
    fn refuse_another_folder(&self) -> Result<(), String> {
        let is_folder = fs::symlink_metadata(&self.path).is_ok_and(|found| found.is_dir());
        if !is_folder || self.registered().is_none() || !self.is_there()? {
            return Err(format!("git lists no worktree at {}", self.path.display()));
        }
        Ok(())
    }

    /// Refuse one the app didn't make: the user may have made their own there since.
    fn refuse_unmarked(&self) -> Result<(), String> {
        let mark = mark_of(&self.path).ok_or("its git folder can't be found")?;
        let made_for = fs::read_to_string(mark).unwrap_or_default();
        if made_for != self.iid.to_string() {
            return Err("it has no mark that the app made it".to_string());
        }
        Ok(())
    }

    /// Refuse while it has references of its own, which go with it.
    fn refuse_own_references(&self) -> Result<(), String> {
        let args = ["for-each-ref", "--count=1", "refs/worktree"];
        let found = read(&self.path, &args).map_err(|err| err.to_string())?;
        if !found.is_empty() {
            return Err("it has references of its own (refs/worktree)".to_string());
        }
        Ok(())
    }

    /// Refuse while another worktree of the repository is in it (agents make some in an ignored
    /// folder, which git would delete with it).
    fn refuse_nested_worktree(&self) -> Result<(), String> {
        let nested = self.listed.iter().find(|listed| {
            let path = &listed.path;
            path.is_dir() && !same_folder(path, &self.path) && is_in_worktree(path, &self.path)
        });
        match nested {
            Some(nested) => Err(format!("worktree {} is in it", nested.path.display())),
            None => Ok(()),
        }
    }

    /// The links to folders in it, at any depth, that git would go through on Windows: not those it
    /// tracks as symbolic links, which it takes out itself. Refuses another repository in it, and a
    /// link in place of something git tracks, which would then be missing.
    fn links_to_take_out(&self) -> Result<Vec<PathBuf>, Kept> {
        let mut links = self.find_folder_links()?;
        if links.is_empty() {
            return Ok(links);
        }
        let tracked = self.tracked().map_err(Kept::Unsure)?;
        let mut replacing = None;
        links.retain(|link| {
            let name = self.name_in_git(link);
            match tracked.get(&name.to_lowercase()) {
                None => true,
                Some(Tracked::Link(exact)) if *exact == name => false,
                Some(_) => {
                    replacing = Some(link.clone());
                    true
                }
            }
        });
        match replacing {
            Some(link) => Err(Kept::Unsure(format!(
                "{} is a link in place of files git tracks",
                link.display()
            ))),
            None => Ok(links),
        }
    }

    /// Every link to a folder in it (none where git follows none), never going through one; refuses
    /// when another repository is in it or a folder can't be read.
    fn find_folder_links(&self) -> Result<Vec<PathBuf>, Kept> {
        let unread = |err: io::Error| Kept::Unsure(format!("a folder in it can't be read: {err}"));
        let mut links = Vec::new();
        let mut folders = vec![self.path.clone()];
        while let Some(folder) = folders.pop() {
            for entry in fs::read_dir(&folder).map_err(unread)? {
                let entry = entry.map_err(unread)?;
                if entry.file_name().eq_ignore_ascii_case(GIT_ENTRY) && folder != self.path {
                    return Err(Kept::Work(UnsavedWork::Repository));
                }
                let kind = entry.file_type().map_err(unread)?;
                if is_folder_link(kind) {
                    links.push(entry.path());
                } else if kind.is_dir() {
                    folders.push(entry.path());
                }
            }
        }
        Ok(links)
    }

    /// What git tracks in it and the folders holding that, by lowercase name.
    fn tracked(&self) -> Result<HashMap<String, Tracked>, String> {
        let args = ["ls-files", "--stage", "-z"];
        let files = read(&self.path, &args).map_err(|err| err.to_string())?;
        let mut tracked = HashMap::new();
        for entry in files.split('\0') {
            let Some((details, name)) = entry.split_once('\t') else {
                continue;
            };
            let kind = match details.starts_with(LINK_MODE) {
                true => Tracked::Link(name.to_string()),
                false => Tracked::Other,
            };
            tracked.insert(name.to_lowercase(), kind);
            for (end, _) in name.match_indices('/') {
                tracked.insert(name[..end].to_lowercase(), Tracked::Other);
            }
        }
        Ok(tracked)
    }

    /// `path`, in it, as git names it.
    fn name_in_git(&self, path: &Path) -> String {
        let inside = path.strip_prefix(&self.path).unwrap_or(path);
        let parts = inside.components();
        let parts: Vec<_> = parts
            .map(|part| part.as_os_str().to_string_lossy())
            .collect();
        parts.join("/")
    }

    /// Take `links` out, only the links themselves, then refuse when another one is there.
    fn take_links_out(&self, links: &[PathBuf]) -> Result<(), Kept> {
        for link in links {
            take_link_out(link)
                .map_err(|err| Kept::Unsure(format!("link {}: {err}", link.display())))?;
        }
        match self.links_to_take_out()?.first() {
            Some(link) => Err(Kept::Unsure(format!(
                "{} is a link made meanwhile",
                link.display()
            ))),
            None => Ok(()),
        }
    }

    /// Its entry among the repository's linked worktrees.
    fn registered(&self) -> Option<&ListedWorktree> {
        let mut linked = self.listed.iter().skip(1);
        linked.find(|listed| same_place(&listed.path, &self.path))
    }

    fn operation_in_progress(&self) -> Result<bool, String> {
        let repo = locate(&self.path).ok_or("its git folder can't be found")?;
        Ok(IN_PROGRESS
            .iter()
            .any(|name| fs::symlink_metadata(repo.git_dir.join(name)).is_ok()))
    }

    /// Refuse while something in it may differ without `git status` telling: files it is told to
    /// skip, and what is in a submodule's folder (git refuses only once the submodule is fetched).
    fn refuse_hidden_changes(&self) -> Result<(), String> {
        let args = ["ls-files", "-v", "--stage", "-z"];
        let files = read(&self.path, &args).map_err(|err| err.to_string())?;
        if files.split('\0').any(|entry| self.may_hide(entry)) {
            return Err("it holds files that git status doesn't look at".to_string());
        }
        Ok(())
    }

    /// Whether `entry` (`<tag> <mode> <object> <stage>TAB<path>`) hides changes from `git status`.
    fn may_hide(&self, entry: &str) -> bool {
        let Some((details, file)) = entry.split_once('\t') else {
            return false;
        };
        let (tag, stage) = details.split_once(' ').unwrap_or((details, ""));
        let file = self.path.join(file);
        if stage.starts_with(SUBMODULE_MODE) {
            return fs::read_dir(file).is_ok_and(|mut inside| inside.next().is_some());
        }
        // Lowercase: `--assume-unchanged`. A sparse checkout skips files that aren't there.
        tag.starts_with(|tag: char| tag.is_ascii_lowercase())
            || (tag == SKIP_WORKTREE_TAG && file.exists())
    }

    /// Have git remove it.
    fn remove(&self) -> Result<Removed, String> {
        let path = self.path.to_str().ok_or("its path isn't Unicode")?;
        let args = [
            // Git looks for changes itself; the user's configuration may hide untracked files.
            "-c",
            "status.showUntrackedFiles=all",
            // Dependencies nest deeper than Windows' 260 characters.
            "-c",
            "core.longpaths=true",
            "worktree",
            "remove",
            path,
        ];
        // Never stopped halfway: that would leave part of a large folder.
        let deadline = Instant::now() + WRITE_DEADLINE;
        let ran = execute(&self.top, &args, None, Access::Write, deadline)
            .and_then(|output| output.into_result());
        if self.is_gone() {
            return Ok(Removed::Whole);
        }
        // Once it started deleting, git drops its entry even when a file couldn't be deleted.
        let listed = list_worktrees(&self.top).map_err(|err| err.to_string())?;
        if !listed.iter().any(|it| same_place(&it.path, &self.path)) {
            return Ok(Removed::Partly);
        }
        Err(ran.map_or_else(|err| err.to_string(), |_| "it is still there".to_string()))
    }

    /// Delete the app's own references for it; one that stays is harmless.
    fn forget_references(&self) {
        for name in [self.put_there_ref(), self.fetched_ref()] {
            let _ = write(&self.top, &["update-ref", "-d", &name]);
        }
    }

    /// Delete the folder of worktrees when it is empty: the system refuses otherwise. A link stays.
    fn remove_empty_parent(&self) {
        let Some(parent) = self.path.parent() else {
            return;
        };
        if fs::symlink_metadata(parent).is_ok_and(|found| found.is_dir()) {
            let _ = fs::remove_dir(parent);
        }
    }
}

/// Something git tracks at a name.
enum Tracked {
    /// A symbolic link, by its exact name.
    Link(String),
    /// A file, or a folder holding tracked files.
    Other,
}

/// Remove `link` itself, not what it leads to; an error when it is no longer a link.
fn take_link_out(link: &Path) -> io::Result<()> {
    if !is_folder_link(fs::symlink_metadata(link)?.file_type()) {
        return Err(io::Error::other("no longer a link to a folder"));
    }
    fs::remove_dir(link)
}

/// Whether it is a junction or a symbolic link to a folder; `false` where git follows neither.
#[cfg(windows)]
fn is_folder_link(kind: fs::FileType) -> bool {
    use std::os::windows::fs::FileTypeExt;
    kind.is_symlink_dir()
}

#[cfg(not(windows))]
fn is_folder_link(_: fs::FileType) -> bool {
    false
}

#[cfg(test)]
mod tests;
