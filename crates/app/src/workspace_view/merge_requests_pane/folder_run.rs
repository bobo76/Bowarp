//! A merge request's run in its project's folder (docs/ux-decisions.md "Merge Requests page",
//! the project folder entries): the folder and the tabs' repositories are found off the UI
//! thread, then the agent's tab opens in that folder on this machine, next to the tabs of
//! that repository; a folder that is gone opens nothing and says so. With "Check out the merge
//! request's branch first" on, the branch is checked out there first (`checkout`).

use std::path::{Path, PathBuf};

use gpui_kit::component::WindowExt;
use gpui_kit::component::notification::Notification;
use gpui_kit::{App, AppContext, Context, Window};
use workspace_model::gitlab::agent_prompt::AgentRun;
use workspace_model::gitlab::project_folder::{TabRepo, repo_tops, tab_to_follow};
use workspace_model::{GroupId, TabId, git};

use super::super::{NewTabPlace, WorkspaceView};
use crate::settings_file;

/// The folder set for project `project_id` of the GitLab URL's subscriptions.
pub(super) fn project_folder(project_id: u64, cx: &App) -> Option<PathBuf> {
    let settings = settings_file::settings(cx);
    let subscriptions = &settings.gitlab_subscriptions;
    let folder = subscriptions.folder(&settings.gitlab_url, project_id)?;
    Some(PathBuf::from(folder))
}

/// Whether a run checks its merge request's branch out before its tab opens.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Branch {
    CheckOutFirst,
    AsIs,
}

/// A local tab, in sidebar order: its id, its group and its folder.
type TabFolder = (TabId, Option<GroupId>, PathBuf);

/// What a run's folder turned out to be.
enum FoundFolder {
    Missing,
    /// In no repository: the tab goes below the selected one.
    Outside,
    /// In the repository at `top`; `tabs` are the local tabs with theirs.
    InRepo {
        top: PathBuf,
        tabs: Vec<TabRepo<TabId, GroupId>>,
    },
}

/// Look `folder` and `tabs` up. Runs `git`: off the UI thread.
fn find_folder(folder: &Path, tabs: Vec<TabFolder>) -> FoundFolder {
    if !folder.is_dir() {
        return FoundFolder::Missing;
    }
    let Some(repo) = git::locate(folder) else {
        return FoundFolder::Outside;
    };
    FoundFolder::InRepo {
        top: repo.root,
        tabs: tab_repos(tabs),
    }
}

/// Each tab with the top of its folder's repository. Runs `git`: off the UI thread.
fn tab_repos(tabs: Vec<TabFolder>) -> Vec<TabRepo<TabId, GroupId>> {
    let (places, folders): (Vec<_>, Vec<_>) = tabs
        .into_iter()
        .map(|(tab, group, folder)| ((tab, group), folder))
        .unzip();
    let tops = repo_tops(&folders);
    places
        .into_iter()
        .zip(tops)
        .map(|((tab, group), top)| TabRepo { tab, group, top })
        .collect()
}

impl WorkspaceView {
    /// Run `run` in `folder`, once it and the tabs' repositories are known, its branch checked
    /// out first as `branch` says.
    pub(super) fn run_agent_in(
        &mut self,
        run: &AgentRun,
        folder: PathBuf,
        branch: Branch,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let tabs = self.local_tab_folders(cx);
        let run = run.clone();
        cx.spawn_in(window, async move |workspace, cx| {
            let (folder, found) = cx
                .background_spawn(async move {
                    let found = find_folder(&folder, tabs);
                    (folder, found)
                })
                .await;
            let _ = workspace.update_in(cx, |workspace, window, cx| {
                workspace.open_run_in(&run, folder, found, branch, window, cx);
            });
        })
        // Not kept: each run opens its own tab, so a second run must not cancel the first.
        .detach();
    }

    /// The local tabs with a known folder, in sidebar order.
    fn local_tab_folders(&self, cx: &App) -> Vec<TabFolder> {
        let local = |id: &TabId| {
            let tab = self.tabs.iter().find(|tab| tab.id == *id)?;
            tab.spec.host.is_none().then_some(tab)
        };
        self.layout
            .tabs()
            .iter()
            .filter_map(|id| {
                let folder = local(id)?.view.read(cx).current_folder()?;
                let group = self.layout.group_of(*id).map(|group| group.id);
                Some((*id, group, folder))
            })
            .collect()
    }

    /// Open `run`'s tab in `folder` as `found` places it, or say the folder is missing; with
    /// [`Branch::CheckOutFirst`], check its branch out first (a folder outside any repository
    /// can't).
    fn open_run_in(
        &mut self,
        run: &AgentRun,
        folder: PathBuf,
        found: FoundFolder,
        branch: Branch,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let place = match found {
            FoundFolder::Missing => {
                let toast = missing_folder_toast(run.project_id, &folder, cx);
                return window.push_notification(toast, cx);
            }
            FoundFolder::Outside if branch == Branch::CheckOutFirst => {
                let toast = not_a_repository_toast(&folder);
                return window.push_notification(toast, cx);
            }
            FoundFolder::InRepo { top, .. } if branch == Branch::CheckOutFirst => {
                return self.check_out_then_run(run, folder, top, window, cx);
            }
            FoundFolder::Outside => self.below_selected(),
            FoundFolder::InRepo { top, tabs } => self.place_in_repo(&top, &tabs),
        };
        let spec = match self.local_agent_spec_in(run.agent, Some(folder), cx) {
            Ok(spec) => spec,
            Err(toast) => return window.push_notification(*toast, cx),
        };
        let first_start_args = run.agent.prompt_args(&run.prompt);
        self.open_tab_once_or_notify(spec, first_start_args, place, window, cx);
    }

    /// Below the selected tab when it is in repository `top` or no tab is; else after the
    /// tabs of that repository in the group of its first one.
    fn place_in_repo(&self, top: &Path, tabs: &[TabRepo<TabId, GroupId>]) -> NewTabPlace {
        let selected = self.active_tab().map(|tab| tab.id);
        tab_to_follow(tabs, selected, top).map_or_else(|| self.below_selected(), NewTabPlace::After)
    }
}

/// The error for a checkout in `folder`, which is in no git repository.
fn not_a_repository_toast(folder: &Path) -> Notification {
    Notification::error(format!(
        "{} is not a git repository: the merge request's branch can't be checked out there.",
        folder.display()
    ))
}

/// The error naming the project's folder that is gone and where to change it.
fn missing_folder_toast(project_id: u64, folder: &Path, cx: &App) -> Notification {
    let settings = settings_file::settings(cx);
    let projects = settings.gitlab_subscriptions.projects(&settings.gitlab_url);
    let project = projects.iter().find(|project| project.id == project_id);
    let name = project.map_or("the project", |project| project.path.as_str());
    Notification::error(format!(
        "The folder of {name}, {}, was not found: change it in Settings → Merge Requests.",
        folder.display()
    ))
}
