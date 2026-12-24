//! A subscribed project's local folder (docs/ux-decisions.md "Merge Requests page", the
//! project folder entries): what the folder set holds, which open tabs' repositories to
//! suggest when none is set, and where a run's new tab goes in the sidebar.

use std::path::{Path, PathBuf};

use super::connection::{ResultLine, Tone};
use super::projects::{is_project_remote, remote_project, shown_remote};
use crate::git;

/// What a project's folder holds, as its subscription row says it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FolderCheck {
    NotFound,
    NotRepository,
    /// A repository whose `origin` is another project (its path on this instance, else the
    /// remote as shown); `None`: it has no `origin`.
    OtherOrigin(Option<String>),
    /// The project's repository: its top folder.
    Repository(PathBuf),
}

impl FolderCheck {
    /// The row's line: a problem warns, the repository's top folder is fine. Paths can be
    /// cut: the whole text is the tooltip.
    pub fn line(&self) -> ResultLine {
        let (tone, text) = match self {
            Self::NotFound => (Tone::Problem, "Folder not found".to_owned()),
            Self::NotRepository => (Tone::Problem, "Not a git repository".to_owned()),
            Self::OtherOrigin(Some(origin)) => (
                Tone::Problem,
                format!("Its origin is {origin}, not this project"),
            ),
            Self::OtherOrigin(None) => (Tone::Problem, "It has no origin remote".to_owned()),
            Self::Repository(top) => (Tone::Fine, top.display().to_string()),
        };
        ResultLine {
            tone,
            details: Some(text.clone()),
            text,
        }
    }
}

/// Check `folder` as project `path`'s on `instance_url` (normalized). Runs `git`: call it
/// off the UI thread.
pub fn check_folder(folder: &Path, instance_url: &str, path: &str) -> FolderCheck {
    if !folder.is_dir() {
        return FolderCheck::NotFound;
    }
    let Some(repo) = git::locate(folder) else {
        return FolderCheck::NotRepository;
    };
    match git::origin_url(&repo.root) {
        Some(remote) if is_project_remote(&remote, instance_url, path) => {
            FolderCheck::Repository(repo.root)
        }
        Some(remote) => FolderCheck::OtherOrigin(Some(
            remote_project(&remote, instance_url).unwrap_or_else(|| shown_remote(&remote)),
        )),
        None => FolderCheck::OtherOrigin(None),
    }
}

/// A repository open in a tab: its top folder and its `origin` remote.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RepoOrigin {
    pub top: PathBuf,
    pub origin: Option<String>,
}

/// The repositories of `folders`, each once, in their order; folders in none are skipped.
/// Runs `git`: call it off the UI thread.
pub fn repo_origins(folders: &[PathBuf]) -> Vec<RepoOrigin> {
    let mut repos: Vec<RepoOrigin> = Vec::new();
    for top in repo_tops(folders).into_iter().flatten() {
        if repos.iter().all(|repo| repo.top != top) {
            let origin = git::origin_url(&top);
            repos.push(RepoOrigin { top, origin });
        }
    }
    repos
}

/// The top folder of the repository of each of `folders` (`None`: in none), each folder
/// asked once. Runs `git`: call it off the UI thread.
pub fn repo_tops(folders: &[PathBuf]) -> Vec<Option<PathBuf>> {
    let mut known: Vec<(&Path, Option<PathBuf>)> = Vec::new();
    folders
        .iter()
        .map(|folder| {
            if let Some((_, top)) = known.iter().find(|(seen, _)| *seen == folder.as_path()) {
                return top.clone();
            }
            let top = git::locate(folder).map(|repo| repo.root);
            known.push((folder, top.clone()));
            top
        })
        .collect()
}

/// The folder suggested for a project with none set, and the other matches.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Suggestion {
    pub folder: PathBuf,
    pub others: Vec<PathBuf>,
}

impl Suggestion {
    /// The row's line naming the folder, then "and N others", every match in the tooltip.
    pub fn line(&self) -> ResultLine {
        let folder = self.folder.display();
        let text = match self.others.len() {
            0 => format!("Open in a tab: {folder}"),
            1 => format!("Open in a tab: {folder} and 1 other"),
            others => format!("Open in a tab: {folder} and {others} others"),
        };
        let all = std::iter::once(&self.folder).chain(&self.others);
        let details = all.map(|folder| folder.display().to_string());
        ResultLine {
            tone: Tone::Neutral,
            text,
            details: Some(details.collect::<Vec<_>>().join("\n")),
        }
    }
}

/// The repositories of `repos` (the selected tab's first, then in sidebar order) whose
/// `origin` is project `path` on `instance_url`; `None` when there is none.
pub fn suggestion(repos: &[RepoOrigin], instance_url: &str, path: &str) -> Option<Suggestion> {
    let mut matches = repos
        .iter()
        .filter(|repo| {
            let origin = repo.origin.as_deref();
            origin.is_some_and(|origin| is_project_remote(origin, instance_url, path))
        })
        .map(|repo| repo.top.clone());
    let folder = matches.next()?;
    Some(Suggestion {
        folder,
        others: matches.collect(),
    })
}

/// A tab as a run's placement sees it: its id, its group (`None`: ungrouped or pinned) and
/// the top folder of its repository (`None`: in none, or on another machine).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TabRepo<Tab, Group> {
    pub tab: Tab,
    pub group: Option<Group>,
    pub top: Option<PathBuf>,
}

/// Count the `tabs` in a working tree of `worktrees` (where the app makes a repository's merge
/// request worktrees) as in repository `repo` itself: by top folder each would be another one.
pub fn count_worktrees_as<Tab, Group>(
    tabs: &mut [TabRepo<Tab, Group>],
    worktrees: &Path,
    repo: &Path,
) {
    for top in tabs.iter_mut().filter_map(|tab| tab.top.as_mut()) {
        if top.starts_with(worktrees) {
            *top = repo.to_path_buf();
        }
    }
}

/// The tab a run in repository `repo` opens right below, `tabs` in sidebar order; `None`:
/// below the selected tab, as without a folder (the selected tab is in that repository, or no
/// tab is). Else the first tab of that repository gives the group, and the new tab goes after
/// the last tab of that group in that repository, so a repository's tabs stay together.
pub fn tab_to_follow<Tab: Copy + PartialEq, Group: PartialEq>(
    tabs: &[TabRepo<Tab, Group>],
    selected: Option<Tab>,
    repo: &Path,
) -> Option<Tab> {
    let in_repo = |tab: &&TabRepo<Tab, Group>| tab.top.as_deref() == Some(repo);
    if tabs
        .iter()
        .filter(in_repo)
        .any(|tab| Some(tab.tab) == selected)
    {
        return None;
    }
    let first = tabs.iter().find(in_repo)?;
    let same_group = tabs
        .iter()
        .filter(in_repo)
        .filter(|tab| tab.group == first.group);
    same_group.last().map(|tab| tab.tab)
}

#[cfg(test)]
mod tests;
